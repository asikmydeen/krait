#!/usr/bin/env python3
"""Compares what two compilers make of the same applications, and how long their commands take.

For each application it says how many functions of the two programs have the same instructions, apart
from the addresses and constants in them, which move with everything else. Then the programs take
turns: the old one, a copy of it, and the new one, in another order in each round. A machine that does
something else slows all three, and the copy shows how far apart two equal programs come out. The
ratios are of medians, with a bootstrap interval of 95 %.

Everything happens outside of the repository, where `mod std;` means the library in each compiler.

usage: python3 benchmarks/validation/applications/releases.py OLD NEW [--rounds N] [--size N] [--json PATH]
"""
import argparse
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

REPO = Path(__file__).resolve().parents[3]
SMALL = 'mod std;\n\nfn main() {\n    let mut v = std::vec::Vec::new();\n    for i in 0..10 { v.push(i * i); }\n    println("sum", v.len());\n}\n'


def instructions(program):
    """The instructions of each function, without the addresses and constants in them."""
    text = subprocess.run(["objdump", "-d", "--no-show-raw-insn", program], capture_output=True, text=True, check=True).stdout
    out, name = {}, None
    for line in text.splitlines():
        if head := re.match(r"^[0-9a-f]+ <(.*)>:$", line):
            name = head[1]
            out[name] = []
        elif name and (code := re.match(r"^\s*[0-9a-f]+:\s*(.*)", line)):
            code = re.sub(r"[;#]\s*(?=0x[0-9a-f]+ <|<).*|//.*", "", code[1])
            out[name].append(re.sub(r"\s+", " ", re.sub(r"0x[0-9a-f]+(?: <[^>]*>)?|\b[0-9a-f]+ <[^>]*>", "N", code)).strip())
    return out


def once(command, **where):
    """Wall and CPU time in milliseconds, and on a Mac the millions of cycles and instructions."""
    mac = sys.platform == "darwin"
    start = time.perf_counter()
    p = subprocess.Popen((["/usr/bin/time", "-l"] if mac else []) + [str(c) for c in command], stdout=subprocess.PIPE, stderr=subprocess.PIPE, **where)
    out, err = p.communicate()
    wall = (time.perf_counter() - start) * 1e3
    if p.returncode:
        sys.exit(f"{command}: {err.decode()[-400:]}")
    found = {"wall_ms": wall}
    if mac:
        for name, words in (("Mcycles", "cycles elapsed"), ("Minstructions", "instructions retired")):
            found[name] = int(re.findall(rf"(\d+)\s+{words}", err.decode())[-1]) / 1e6
    return out, found


def ratio(a, b):
    """That of the medians of paired rounds, and the interval that a bootstrap gives it."""
    r, n = random.Random(1), len(a)
    many = sorted(statistics.median(b[i] for i in s) / statistics.median(a[i] for i in s) for s in ([r.randrange(n) for _ in range(n)] for _ in range(4000)))
    return [round(x, 4) for x in (statistics.median(b) / statistics.median(a), many[100], many[3899])]


def race(commands, rounds, **where):
    """Runs {name: command} in turns, after one round that does not count."""
    r, said, times = random.Random(1), None, {name: [] for name in commands}
    for n in range(rounds + 1):
        for name in r.sample(list(commands), len(commands)):
            out, found = once(commands[name], **where)
            said = out if said is None else said
            if out != said:
                sys.exit(f"{commands[name]} says something else")
            if n:
                times[name].append(found)
    medians, ratios = {}, {}
    for key in times["old"][0]:
        column = {name: [t[key] for t in all] for name, all in times.items()}
        medians[key] = {name: round(statistics.median(v), 2) for name, v in column.items()}
        ratios[key] = {name: ratio(column["old"], column[name]) for name in ("copy", "new")}
    return {"rounds": rounds, "median": medians, "ratio": ratios}


def show(name, found):
    print(name + (f"  ({found['same']} of {found['functions']} functions have the same instructions)" if "same" in found else ""))
    for key, r in found["ratio"].items():
        print(f"  {key:14}{found['median'][key]['old']:9.2f}  copy {r['copy'][0]:.3f} [{r['copy'][1]:.3f}, {r['copy'][2]:.3f}]"
              f"  new {r['new'][0]:.3f} [{r['new'][1]:.3f}, {r['new'][2]:.3f}]")


def main():
    cli = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    cli.add_argument("old", type=Path)
    cli.add_argument("new", type=Path)
    cli.add_argument("--rounds", type=int, default=30)
    cli.add_argument("--size", type=int, default=15000, help="orders; there are 3 rows of SQLite and 20 of the weather for each")
    cli.add_argument("--json", type=Path)
    args = cli.parse_args()
    with tempfile.TemporaryDirectory(prefix="saanru-releases-") as tmp:
        tmp = Path(tmp).resolve()
        bench = tmp / "benchmarks"
        for folder in ("packages", "real"):
            shutil.copytree(REPO / "benchmarks" / folder, bench / folder, ignore=shutil.ignore_patterns("__pycache__", ".saanru"))
        shutil.copytree(REPO / "registry", tmp / "registry")
        (tmp / "small.snru").write_text(SMALL)
        runpy.run_path(str(REPO / "benchmarks/validation/compiler/blood_check.py"))["project"](tmp / "large", "saanru", 32, 64)
        compilers = {}
        for name, path in (("old", args.old), ("copy", args.old), ("new", args.new)):
            compilers[name] = shutil.copy(path, tmp / f"saanru-{name}")
        env = {**os.environ, "SAANRU_OFFLINE": "1", "SAANRU_CACHE": str(tmp / "cache")}
        version = lambda k: subprocess.check_output([k, "version"], text=True).strip()
        report = {"old": version(compilers["old"]), "new": version(compilers["new"]), "platform": platform.platform(),
                  "cores": os.cpu_count(), "load_before": round(os.getloadavg()[0], 1), "size": args.size, "applications": {}, "commands": {}}

        orders, stations = tmp / "orders.json", tmp / "stations.txt"
        runpy.run_path(str(bench / "packages/bench.py"))["orders"](orders, args.size)
        runpy.run_path(str(bench / "real/bench.py"))["measurements"](stations, args.size * 20, seed=3)
        for name, source, given in [("orders", "packages/json_orders.snru", orders), ("sqlite", "packages/sqlite_rows.snru", args.size * 3), ("stations", "real/stations.snru", stations)]:
            programs = {}
            for who, saanru in compilers.items():
                programs[who] = tmp / f"{name}-{who}"
                built = subprocess.run([saanru, "build", bench / source, "-o", programs[who]], env=env, cwd=tmp, capture_output=True, text=True)
                if built.returncode:
                    sys.exit(f"{who} compiler, {source}: {built.stdout}{built.stderr}")
            a, b = instructions(programs["old"]), instructions(programs["new"])
            found = race({who: [p, given] for who, p in programs.items()}, args.rounds)
            report["applications"][name] = {"functions": len(a), "same": sum(a[f] == b.get(f) for f in a),
                                            "instructions": [sum(map(len, a.values())), sum(map(len, b.values()))], **found}
            show(name, report["applications"][name])
        for name, command in [("check of a small program", ["check", "small.snru"]), ("run of a small program", ["run", "small.snru"]),
                              ("check of orders", ["check", bench / "packages/json_orders.snru"]),
                              ("check of 2,082 functions", ["check", tmp / "large/main.snru"])]:
            report["commands"][name] = race({who: [k, *command] for who, k in compilers.items()}, args.rounds, cwd=tmp, env=env)
            show(name, report["commands"][name])
        report["load_after"] = round(os.getloadavg()[0], 1)
    if args.json:
        args.json.write_text(json.dumps(report, indent=1) + "\n")


if __name__ == "__main__":
    main()
