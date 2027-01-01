"""Time six checksum-verified FFI paths with the same Saanru input."""
import argparse
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--saanru", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=5)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("rounds must be positive")
    binary = args.saanru.resolve()
    source = Path(__file__).with_name("batch_checked.snru").resolve()
    env = dict(os.environ, SAANRU_PYTHON=os.environ.get("SAANRU_PYTHON") or sys.executable)
    expected = 4096 * sum(range(1, 257))
    samples = []
    clock_minima = []
    local_ns = []
    with tempfile.TemporaryDirectory() as tmp:
        env["SAANRU_CACHE"] = str(Path(tmp) / "cache")
        exe = Path(tmp) / "checked"
        subprocess.run([binary, "build", source, "-o", exe], cwd=tmp, env=env,
                       check=True, capture_output=True, text=True)
        for _ in range(args.rounds):
            out = subprocess.run([exe], cwd=tmp, env=env, check=True,
                                 capture_output=True, text=True, timeout=60).stdout.splitlines()
            if not out or out[0].split() != ["checksum", str(expected)]:
                raise ValueError(out)
            values = {}
            clock, minimum_ns = out[1].split()
            if clock != "clock":
                raise ValueError(out)
            clock_minima.append(int(minimum_ns))
            native, native_ns = out[-1].split()
            if native != "saanru" or len(out) != 6:
                raise ValueError(out)
            local_ns.append(int(native_ns))
            for line in out[2:-1]:
                lang, scalar, batch = line.split()
                values[lang] = {"scalar_ns": int(scalar), "batch_ns": int(batch)}
            if sorted(values) != ["javascript", "python", "rust"]:
                raise ValueError(out)
            samples.append(values)
    print(json.dumps({"count": 1048576, "checksum_each": expected, "rounds": args.rounds,
                      "clock": "Rust std::time::Instant::elapsed().as_nanos() through a scalar extern rust function",
                      "minimum_adjacent_clock_delta_ns": clock_minima,
                      "work": "sum of (x + 1), x[i] = i mod 256; 1 scalar call per element or 1 batch call",
                      "saanru_local_ns": local_ns,
                      "median_saanru_local_ns": statistics.median(local_ns),
                      "median_ns": {lang: {how: statistics.median(s[lang][how] for s in samples)
                                           for how in ["scalar_ns", "batch_ns"]}
                                    for lang in ["python", "javascript", "rust"]},
                      "samples": samples}, indent=2))


if __name__ == "__main__":
    main()
