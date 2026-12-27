# Profile-guided application builds

The runner builds each checked Krait application with ordinary Clang optimization,
trains an instrumented build, then builds it again using the merged LLVM profile.
JSON orders use nested lists, the generic map and vector libraries. SQLite calls
the native database API. The weather-station parser has contracts on buffer offsets,
scans input and aggregates it by station. Each timed run must match the independent
Python implementation. JSON comparisons parse the result so object key order is immaterial.

```sh
LLVM_PROFDATA="$(xcrun --find llvm-profdata)" \
python3 -B benchmarks/validation/applications/pgo.py \
  --krait target/release/krait --rounds 15 --size 5000 \
  --environment "reserved host name, processor model and OS" --output report.json
```

On Linux set `CC` and `LLVM_PROFDATA` to a matching Clang toolchain. The machine
also needs SQLite development libraries. Measurements include launching the native
binary and capturing its output. Input generation, compilation, profile merging and
checking the output take place outside the timer. Each application first runs both
executables once. Measured pairs then alternate order. Training uses one third as
many rows as measurement. The oracle runs on both inputs. The report records all
timings, image sizes, compiler identity, toolchain and an operator-supplied host
description. The runner never changes the default optimization settings.

A three-pair smoke collection on a shared 18-core Apple M5 Pro with other validation
running exercised this procedure at `--size 600`. It does not establish a performance
budget. Reserve the host before collecting release baselines. Repeat the baseline under
the same conditions to measure run-to-run variation before selecting an application budget.

Once repeated baseline collections use the same reserved host, compiler and workload,
`python3 budget.py calibrate baseline-1.json baseline-2.json --output budget.json`
sets a ceiling for each ordinary and PGO workload to the slowest observed session median.
`python3 budget.py check budget.json candidate.json` recomputes the candidate medians and
fails for an overrun, a missing sample, or a different environment or workload configuration.
A ceiling from two collections describes only those two collections; increase independent
runs to cover the normal variation on that host. A third session of the same compiler is above the slower one
of two in one of three cases. If the six numbers vary on their own, an unchanged compiler passes all
of them less than one time in ten. So this is no test for a release.

## Comparing two releases

`releases.py` needs no reserved machine. It builds the three applications with both compilers, says how many
of their functions have the same instructions, and lets the programs take turns. A second copy of the
old program shows how far apart two equal programs come out at that moment. It does the same for
`check` and `run` of small and large programs.

```sh
python3 benchmarks/validation/applications/releases.py ~/krait-0.2.3 target/release/krait \
  --rounds 60 --size 15000 --json report.json
```

Cycles and instructions are only counted on macOS. The folder `releases/` has two sessions for 0.3.0 against
0.2.3. [What they say](../../../docs/BLOOD_ADOPTION.md#against-krait-023)
