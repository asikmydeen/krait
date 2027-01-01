#!/usr/bin/env python3
"""Runs the packages json, csv, args, dates and sqlite against libraries of other languages.

Each task is the same program in Saanru, Python, Node.js and Rust, written the way one would
write it there. All of them have to print the same, byte for byte, before anything is timed.
Times are medians of whole processes, with the start of the process in them. They run one after
the other, in another order in each round.
Memory is the most that the process had.

usage: python3 benchmarks/packages/bench.py [json] [csv] [args] [dates] [sqlite]
           [--runs N] [--scale X] [--json PATH] [--saanru PATH] [--keep DIR]
"""
import argparse
import hashlib
import json
import os
import platform
import random
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timedelta, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
CARGO = """[package]
name = "others"
version = "0.0.0"
edition = "2021"

[dependencies]
chrono = "0.4"
clap = { version = "4", features = ["derive"] }
csv = "1"
rusqlite = "0.37"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
"""
# For each task its programs, and what they use. The first one of each language is the usual way.
TASKS = {
    "json": {
        "saanru": ("json_orders.snru", "json"),
        "saanru_structs": ("json_structs.snru", "json, structs"),
        "rust": ("json_orders.rs", "serde_json"),
        "rust_structs": ("json_structs.rs", "serde_json, structs"),
        "node": ("json_orders.mjs", "JSON"),
        "python": ("json_orders.py", "json"),
    },
    "csv": {
        "saanru": ("csv_filter.snru", "csv"),
        "saanru_fields": ("csv_fields.snru", "csv, each field"),
        "rust": ("csv_filter.rs", "csv"),
        "node": ("csv_filter.mjs", "papaparse"),
        "python": ("csv_filter.py", "csv"),
    },
    "args": {
        "saanru": ("args_start.snru", "args"),
        "rust": ("args_start.rs", "clap"),
        "node": ("args_start.mjs", "parseArgs"),
        "python": ("args_start.py", "argparse"),
    },
    "dates": {
        "saanru": ("dates_log.snru", "dates"),
        "rust": ("dates_log.rs", "chrono"),
        "node": ("dates_log.mjs", "dayjs"),
        "python": ("dates_log.py", "datetime"),
    },
    "sqlite": {
        "saanru": ("sqlite_rows.snru", "sqlite"),
        "rust": ("sqlite_rows.rs", "rusqlite"),
        "node": ("sqlite_rows.mjs", "node:sqlite"),
        "python": ("sqlite_rows.py", "sqlite3"),
    },
}
LANGUAGES = {".snru": "Saanru", ".rs": "Rust", ".mjs": "Node.js", ".py": "Python"}
# Linux counts for a new process what the one had that starts it. So this small one does, and says
# how many nanoseconds and kilobytes the program took.
STARTER = r"""
#define _DEFAULT_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
int main(int argc, char** argv) {
    struct timespec a, b;
    struct rusage used;
    int status = 1;
    clock_gettime(CLOCK_MONOTONIC, &a);
    pid_t pid = fork();
    if (pid == 0) { dup2(open("/dev/null", O_WRONLY), 1); execv(argv[1], argv + 1); _exit(127); }
    wait4(pid, &status, 0, &used);
    clock_gettime(CLOCK_MONOTONIC, &b);
    printf("%lld %ld %d", (b.tv_sec - a.tv_sec) * 1000000000LL + b.tv_nsec - a.tv_nsec, used.ru_maxrss, status);
    return argc < 2;
}
"""


# ---------------------------------------------------------------- data

WORDS = "red green small large old new light dark plain round tea milk rice salt bread lamp table chair paper glass".split()


def orders(path, count):
    """Orders as JSON, with a few characters that need an escape or more than one byte."""
    r = random.Random(1)
    name = lambda: " ".join(r.choice(WORDS) for _ in range(r.randrange(1, 4))) + r.choice(["", "", "", " é", " \"xl\"", "\n", " 茶"])
    # The names of the members are in order, because serde_json sorts them.
    all = [
        {
            "by": {"city": r.choice(WORDS).capitalize(), "name": name()},
            "id": i,
            "items": [{"count": r.randrange(1, 9), "name": name(), "price": r.randrange(100, 9999)} for _ in range(r.randrange(1, 5))],
            "mass": r.randrange(1, 9999) + r.choice([0.25, 0.1, 0.375]),
            "note": r.choice([None, name()]),
            "paid": r.random() < 0.7,
        }
        for i in range(count)
    ]
    path.write_text(json.dumps(all, ensure_ascii=False), encoding="utf-8")


def rows(path, count):
    r = random.Random(1)
    with open(path, "w", encoding="utf-8", newline="") as f:
        f.write("id,name,city,price,note\n")
        for i in range(count):
            name = r.choice(WORDS) + " " + r.choice(WORDS)
            f.write(f"{i}," + r.choice([name, name, name, f'"{name}, large"', f'"the ""{name}"""']) + f",{r.choice(WORDS)},{r.randrange(10000)},{r.choice(['', 'é', name])}\n")


def times(path, count):
    r = random.Random(1)
    start = datetime(1990, 1, 1, tzinfo=timezone.utc)
    with open(path, "w", encoding="utf-8") as f:
        for _ in range(count):
            zone = r.choice([0, 60, 120, -300, -480, 330])
            t = start + timedelta(seconds=r.randrange(1_600_000_000))
            f.write((t + timedelta(minutes=zone)).strftime("%Y-%m-%dT%H:%M:%S") + ("Z" if zone == 0 else f"{'-' if zone < 0 else '+'}{abs(zone) // 60:02}:{abs(zone) % 60:02}") + "\n")


# ---------------------------------------------------------------- building


def run(command, **more):
    r = subprocess.run(command, capture_output=True, text=True, **more)
    if r.returncode:
        sys.exit(f"error: {' '.join(map(str, command))}\n{r.stdout}{r.stderr}")
    return r.stdout


def renew(file):
    """macOS starts a program faster that it has known for a while. A new name in the signature makes all new."""
    if sys.platform == "darwin":
        run(["codesign", "--force", "--sign", "-", "--identifier", f"bench-{time.time_ns()}", file])
    return [file]


def build(names, saanru, tmp):
    """The programs that can run here, as {task: {program: command}}, and the versions of the libraries."""
    commands, libraries = {}, {}
    programs = [(name, program, HERE / file) for name in names for program, (file, _) in TASKS[name].items()]
    of = lambda suffix: [p for p in programs if p[2].suffix == suffix]
    for name, program, file in of(".snru"):
        run([saanru, "build", file, "-o", tmp / file.stem])
        commands[name, program] = renew(tmp / file.stem)
    for name, program, file in of(".py"):
        commands[name, program] = [sys.executable, file]
    if shutil.which("cargo"):
        crate = tmp / "rust"
        (crate / "src/bin").mkdir(parents=True, exist_ok=True)
        (crate / "Cargo.toml").write_text(CARGO)
        for name, program, file in of(".rs"):
            shutil.copy(file, crate / "src/bin")
        run(["cargo", "build", "--release"], cwd=crate)
        for name, program, file in of(".rs"):
            commands[name, program] = renew(shutil.copy(crate / "target/release" / file.stem, tmp / f"{file.stem}_rust"))
        lock = (crate / "Cargo.lock").read_text().split("[[package]]")
        for p in lock:
            for name in ("chrono", "clap", "csv", "rusqlite", "serde_json"):
                if f'name = "{name}"\n' in p:
                    libraries[name] = p.split('version = "')[1].split('"')[0]
    if shutil.which("node") and shutil.which("npm"):
        folder = tmp / "node"
        folder.mkdir(exist_ok=True)
        (folder / "package.json").write_text('{"private": true}')
        run(["npm", "install", "--silent", "papaparse@5", "dayjs@1"], cwd=folder)
        for name in ("papaparse", "dayjs"):
            libraries[name] = json.loads((folder / f"node_modules/{name}/package.json").read_text())["version"]
        for name, program, file in of(".mjs"):
            shutil.copy(file, folder)
            commands[name, program] = [shutil.which("node"), "--no-warnings", folder / file.name]
    return {name: {p: commands[name, p] for p in TASKS[name] if (name, p) in commands} for name in names}, libraries


# ---------------------------------------------------------------- measuring


def once(command, starter):
    """Seconds, and the most memory it had. `subprocess` would add some milliseconds of its own."""
    command = list(map(str, command))
    if starter:
        took, most, status = map(int, run([starter, *command]).split())
        took, most = took / 1e9, most * 1024
    else:
        start = time.perf_counter()
        pid = os.posix_spawn(command[0], command, os.environ, file_actions=[(os.POSIX_SPAWN_OPEN, 1, os.devnull, os.O_WRONLY, 0)])
        _, status, usage = os.wait4(pid, 0)
        took, most = time.perf_counter() - start, usage.ru_maxrss
    if os.waitstatus_to_exitcode(status):
        sys.exit(f"error: {' '.join(command)} ended with {os.waitstatus_to_exitcode(status)}")
    return took, most


def race(commands, runs, starter):
    want = None
    for name, command in commands.items():
        r = subprocess.run(command, capture_output=True)
        if r.returncode:
            sys.exit(f"error: {name} ended with {r.returncode}: {r.stderr.decode()[-1500:]}")
        got = hashlib.sha256(r.stdout).hexdigest()
        want = want or got
        if got != want:
            sys.exit(f"error: {name} prints something else; nothing is timed\n{r.stdout[-300:]}")
    took, memory, order = {n: [] for n in commands}, {n: [] for n in commands}, list(commands)
    for n in range(runs + 1):
        # What ran before counts too: after a large process the next one starts later.
        random.Random(n).shuffle(order)
        for name in order:
            seconds, most = once(commands[name], starter)
            if n:  # The first round is to warm up.
                took[name].append(seconds)
                memory[name].append(most)
    return {n: {"ms": round(statistics.median(took[n]) * 1000, 1), "best_ms": round(min(took[n]) * 1000, 1), "mb": round(statistics.median(memory[n]) / 1e6, 1)} for n in commands}


def show(title, name, found):
    print(f"\n{title}\n\n| | Time | Memory |\n|---|---:|---:|")
    for program, t in found.items():
        file, library = TASKS[name][program]
        print(f"| {LANGUAGES[Path(file).suffix]}, `{library}` | {t['ms']:.{0 if t['ms'] >= 100 else 1}f} ms | {t['mb']:.0f} MB |")


def version(*command):
    try:
        return subprocess.run(command, capture_output=True, text=True).stdout.split("\n")[0].strip()
    except FileNotFoundError:
        return None


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("tasks", nargs="*", metavar="task", help=", ".join(TASKS))
    ap.add_argument("--runs", type=int, default=11)
    ap.add_argument("--scale", type=float, default=1, help="more or less data")
    ap.add_argument("--json", default=str(HERE / "results.json"))
    ap.add_argument("--saanru", default="saanru", help="the compiler to use")
    ap.add_argument("--keep", help="folder for what is built, to build it only once")
    args = ap.parse_args()
    names = args.tasks or list(TASKS)
    args.saanru = shutil.which(args.saanru) or sys.exit(f"error: there is no {args.saanru}; name the compiler with --saanru")
    if wrong := [n for n in names if n not in TASKS]:
        ap.error(f"no task {wrong[0]}; there are {', '.join(TASKS)}")
    chip = version("sysctl", "-n", "machdep.cpu.brand_string") if sys.platform == "darwin" else platform.processor() or platform.machine()
    result = {
        "machine": f"{chip}, {os.cpu_count()} cores, {platform.system()} {platform.release()}",
        "versions": {k: v for k, v in {"saanru": version(args.saanru, "version"), "c": version("cc", "--version"), "rust": version("rustc", "--version"), "node": version("node", "--version"), "python": platform.python_version()}.items() if v},
        "runs": args.runs,
        "tasks": {},
    }
    with tempfile.TemporaryDirectory(prefix="saanru-packages-") as folder:
        tmp = Path(args.keep or folder)
        tmp.mkdir(parents=True, exist_ok=True)
        made, result["libraries"] = build(names, args.saanru, tmp)
        starter = None
        if sys.platform != "darwin":
            starter = tmp / "starter"
            (tmp / "starter.c").write_text(STARTER)
            run(["cc", "-O2", "-o", starter, tmp / "starter.c"])
        size = lambda n: max(1, int(n * args.scale))
        data = {"json": (orders, size(200_000)), "csv": (rows, size(1_000_000)), "dates": (times, size(1_000_000))}
        for name in names:
            more, title = [], ""
            if name in data:
                make, count = data[name]
                path = tmp / f"{name}-{count}.txt"
                make(path, count)
                more, title = [path], f"{name}: {count:,} {'orders' if name == 'json' else 'rows' if name == 'csv' else 'times'}, {path.stat().st_size / 1e6:.0f} MB"
            elif name == "sqlite":
                more, title = [str(size(500_000))], f"sqlite: {size(500_000):,} rows written and read"
            else:
                more, title = "-w 640 --verbose --out=small a.png b.png c.png".split(), "args: one start of a program"
            found = race({program: [*command, *more] for program, command in made[name].items()}, args.runs * (3 if name == "args" else 1), starter)
            result["tasks"][name] = {"what": title, "times": found}
            show(title, name, found)
    Path(args.json).write_text(json.dumps(result, indent=1) + "\n")
    print(f"\n{result['machine']}; {result['versions']}; {result['libraries']}; wrote {args.json}")


if __name__ == "__main__":
    main()
