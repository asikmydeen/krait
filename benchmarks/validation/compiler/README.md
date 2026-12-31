# Fresh and incremental command-line checks

This generated project has 32 modules each containing 64 leaves and one group function. With a main and an independent function the total is 2,082 functions. Every round starts a new project directory and a new Blood database. Each timed operation starts a fresh compiler process. Within each round the same database and sources carry over to the next command. The operations are a fresh check, an unchanged check, editing an unused function body, breaking a called signature and restoring that signature. The driver checks the exit status each time, and requires a diagnostic mentioning the bool argument when the caller breaks. It alternates the two compilers’ order over seven rounds.

From this directory, set KRAIT and BLOOD to the release executables.

```sh
python3 -B blood_check.py --krait "$KRAIT" --blood "$BLOOD" \
  --groups 32 --leaves 64 --rounds 7
```

The inputs exercise many small non-generic functions. Actual projects with foreign modules, large specializations or expensive proof searches can have different bottlenecks. Each compiler performs its own normal front-end checks. [Blood 0.0.24](https://github.com/anomalyco/blood/releases/tag/v0.0.24) · [Rust compiler performance tracking](https://github.com/rust-lang/rustc-perf)

## Opt-in regression budgets

Save two complete outputs from the same driver with shell redirection. Build the baseline and candidate Krait binaries with the same profile. On the same host, use the same Blood binary, solver settings and power mode for both collections. Choose a tolerance for the workload and the variability you observed.

```sh
python3 -B blood_check.py --krait "$BASELINE_KRAIT" --blood "$BLOOD" \
  --groups 32 --leaves 64 --rounds 7 > baseline-budget.json
python3 -B blood_check.py --krait "$CANDIDATE_KRAIT" --blood "$BLOOD" \
  --groups 32 --leaves 64 --rounds 7 > candidate-budget.json
python3 -B budget.py baseline-budget.json candidate-budget.json --mode raw --tolerance-percent 10
python3 -B budget.py baseline-budget.json candidate-budget.json --mode paired --tolerance-percent 10
python3 -B budget_test.py
```

The percentage in the example is an explicit caller choice. Each of the five operations must stay at or below it. The command emits a JSON report with both medians, the percentage change and each verdict. Exit 0 means all steps passed, 1 means at least one exceeded the budget, and 2 signals invalid or incomparable inputs.

Raw mode compares the two Krait medians in milliseconds. Paired mode first divides each Krait duration by the Blood duration for the same step and round, then compares the two medians of those ratios. A positive change indicates more Krait time, or a higher Krait-to-Blood ratio, respectively. Run both modes to see whether the control moved as well. A slower Blood control can improve a ratio while absolute Krait latency rises. Round pairing reduces some shared load effects. It cannot correct for independent compiler behavior, thermal changes, system load or startup-order bias, and a tolerance is not a statistical confidence interval.

The comparator verifies the raw samples and their reported medians in both languages for every step. Inputs must agree on workload size, number of rounds, OS/architecture, CPU model and count, Python version, and the hashes of the driver and Blood binary. Krait's version may differ. Environment settings outside those recorded fields remain the caller's responsibility.

The archived `main.json`, `ports.json` and `integrated.json` predate per-run environment metadata. The budget tool rejects these inputs. The historical measurements are available in the [original report](../../../docs/EXTERNAL_VALIDATION.md).

## A project with installed foreign dependencies

Run the Dispatch comparison with an installed copy of the updated example. Each
process checks the same server entry offline. The runner compares the complete
JSON result, warms each binary once and alternates order over nine measured
pairs. Each checked binary has its own initially empty cache. The updated
application fixture is pinned in the [Dispatch replay](../web/2026-12-27/dispatch-source-sha256.json).

```sh
python3 -B project_check.py --baseline "$OLD_KRAIT" --candidate "$NEW_KRAIT" \
  --entry "$DISPATCH/app/src/server.kr" --pairs 9
```

On the shared Apple M5 Pro, the medians were 155.36 ms before and 149.34 ms
after. The median paired saving was 10.00 ms. Both binaries reported 67 proved,
nine unproved and 23 assumed contract entries. [Application samples](dispatch-check.json)

## First rejection and repair in Krait

Compare two Krait builds on a signature edit with fresh CLI processes. The
default mixed fixture extends the graph above with a second caller in another
file, a generic identity function and a statically checked precondition. A
changed parameter must diagnose both callers. A subsequent edit breaks the
precondition. Repairing the signature must leave exactly the contract error,
and the last repair must restore the original contract counts. The scalar
fixture keeps the graph used in the Blood comparison.

```sh
python3 -B signature_check.py --baseline "$OLD_KRAIT" --candidate "$NEW_KRAIT" \
  --scenario mixed --groups 32 --leaves 64 --pairs 9
```

Both compilers visit the same files with separate stores, in alternating
order. Each pair starts with empty stores. An untimed baseline process with
a new store checks each state independently. The runner verifies the expected
diagnostics and compares the complete JSON output, stderr and exit status to
that cold result. The report omits one warmup pair, includes each sample in
milliseconds and distinguishes the first rejection from a repeat of the same
invalid source. For the original scalar graph, use `--scenario scalar`.

Use `--scenario commonmark` to exercise the renderer in `examples/commonmark`.
The driver copies its Krait sources before each pair, changes the parameter of
`text::ascii_punct` from an integer to a Boolean, then restores it. Six calls
in three files must fail in the same order and at the same locations as a
fresh baseline check. A repair must restore the original successful report.

A checker build based on `d8f5caa` retained the final round's declarations.
It also retained expression types when every function had just been typed
against those declarations and no expression had since been rewritten. Each
check still derived its proofs. These measurements used the commands above
on a shared 18-core Apple M5 Pro, macOS 27.3, with nine measured pairs per
scenario and the default compiler thread count. Times are milliseconds.

| First rejection | Baseline median | Candidate median | Median paired saving |
|---|---:|---:|---:|
| [2,082 scalar functions](signature-scalar-macos-arm64.json) | 46.199 | 43.330 | 1.072 |
| [2,085 functions with generics and a contract](signature-mixed-macos-arm64.json) | 39.776 | 38.260 | 1.516 |
| [CommonMark application](signature-commonmark-macos-arm64.json) | 59.227 | 59.892 | −1.386 |

The two generated graphs improved on this host. CommonMark's first rejection
took longer. The JSON files include the repair timings and every paired sample.
