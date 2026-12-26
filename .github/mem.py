#!/usr/bin/env python3
"""Most memory and time of programs, one after the other in turns.

usage: mem.py [--runs N] NAME=PROGRAM ... -- ARGS"""
import os
import random
import statistics
import sys
import time

args = sys.argv[1:]
runs = 11
if args[0] == "--runs":
    runs = int(args[1])
    args = args[2:]
cut = args.index("--") if "--" in args else len(args)
programs = dict(a.split("=", 1) for a in args[:cut])
more = args[cut + 1:]


def once(command):
    start = time.perf_counter()
    pid = os.posix_spawn(command[0], command, os.environ, file_actions=[(os.POSIX_SPAWN_OPEN, 1, os.devnull, os.O_WRONLY, 0)])
    _, status, usage = os.wait4(pid, 0)
    took = time.perf_counter() - start
    if os.waitstatus_to_exitcode(status):
        sys.exit(f"{command} ended with {os.waitstatus_to_exitcode(status)}")
    return took * 1000, usage.ru_maxrss / (1e6 if sys.platform == "darwin" else 1e3), usage.ru_utime * 1000, usage.ru_stime * 1000, usage.ru_minflt


found = {n: [] for n in programs}
for k in range(runs + 1):
    names = list(programs)
    random.Random(k).shuffle(names)
    for n in names:
        r = once([programs[n], *more])
        if k:
            found[n].append(r)
wide = max(map(len, programs))
print(f"{'':{wide}}  {'ms':>7} {'best':>7} {'MB':>8} {'user':>7} {'sys':>6} {'faults':>7}")
for n, rs in found.items():
    c = list(zip(*rs))
    print(f"{n:{wide}}  {statistics.median(c[0]):7.1f} {min(c[0]):7.1f} {statistics.median(c[1]):8.3f} {statistics.median(c[2]):7.1f} {statistics.median(c[3]):6.1f} {statistics.median(c[4]):7.0f}")
