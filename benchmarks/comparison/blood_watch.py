"""Compare two Saanru watch processes on the graph used by blood_check.py."""
import argparse
from contextlib import ExitStack
import hashlib
import json
from pathlib import Path
import platform
import re
import statistics
import subprocess
import tempfile

from blood_check import project


def checked(process):
    for line in process.stderr:
        if "[saanru watch] checked" in line:
            match = re.search(r" in (\d+\.\d+) ms \(ok\)$", line)
            if match:
                summary = json.loads(process.stdout.readline())
                assert summary.get("event") == "summary" and summary["status"] == "ok", summary
                return float(match.group(1))
            raise RuntimeError(line.strip())
    raise RuntimeError(f"watch exited before the next check: {process.wait()}")


def stop(process):
    if process.poll() is None:
        process.kill()
    process.wait()
    process.stdout.close()
    process.stderr.close()


def experiment(binaries, rounds, edits, groups, leaves):
    samples = {kind: {key: [] for key in binaries} for kind in ("first", "edits")}
    for trial in range(rounds):
        with tempfile.TemporaryDirectory() as tmp, ExitStack() as stack:
            processes = {}
            bodies = {}
            order = list(binaries) if trial % 2 == 0 else list(reversed(binaries))
            for key in order:
                work = Path(tmp) / key
                bodies[key], _ = project(work, "saanru", groups, leaves)
                cmd = [binaries[key], "check", "main.snru", "--json", "--watch", "--max-checks", str(edits + 1)]
                p = subprocess.Popen(cmd, cwd=work, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
                stack.callback(stop, p)
                processes[key] = p
                samples["first"][key].append(checked(p))
            for step in range(edits):
                order = list(binaries) if (step + trial) % 2 == 0 else list(reversed(binaries))
                for key in order:
                    body = bodies[key]
                    old = body.read_text()
                    new = old.replace("x + 1", "x + 2") if step % 2 == 0 else old.replace("x + 2", "x + 1")
                    assert new != old
                    update = body.with_suffix(".next")
                    update.write_text(new)
                    update.replace(body)
                    samples["edits"][key].append(checked(processes[key]))
            for p in processes.values():
                assert p.wait(timeout=10) == 0
                assert not p.stdout.read()
    return samples


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("uncached", "cached"):
        parser.add_argument("--" + key, required=True, type=lambda p: Path(p).resolve(strict=True))
    for key, count in (("rounds", 4), ("edits", 16), ("groups", 32), ("leaves", 64)):
        parser.add_argument("--" + key, type=int, default=count)
    args = parser.parse_args()
    if min(args.rounds, args.edits, args.groups, args.leaves) < 1:
        parser.error("rounds, edits, groups and leaves must all be positive")
    binaries = {key: getattr(args, key) for key in ("uncached", "cached")}
    identity = {key: {"version": subprocess.check_output([binary, "version"], text=True).strip(),
                      "sha256": hashlib.sha256(binary.read_bytes()).hexdigest()} for key, binary in binaries.items()}
    samples = experiment(binaries, args.rounds, args.edits, args.groups, args.leaves)
    medians = {phase: {key: statistics.median(values) for key, values in run.items()} for phase, run in samples.items()}
    paired = [a - b for a, b in zip(samples["edits"]["uncached"], samples["edits"]["cached"])]
    result = {"system": platform.platform(), "binaries": identity,
              "rounds": args.rounds, "edits_per_round": args.edits, "groups": args.groups, "leaves_per_group": args.leaves,
              "median_ms": medians, "median_paired_edit_saving_ms": statistics.median(paired),
              "faster_pairs": sum(d > 0 for d in paired), "samples_ms": samples}
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
