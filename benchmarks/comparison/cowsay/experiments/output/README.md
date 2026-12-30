# Cowsay output buffering

Krait’s width-40 renderer prints a batch after at least 65,536 bytes, then discards the string. On the archived 10 MB public corpus, retaining that allocation reduced native child CPU time by 7.0%. Reserving once per row reduced child CPU time by 4.1% with no distinguishable elapsed-time change. Printing each row in four pieces instead cost 45.1% more CPU. Keep batching on this workload. Retaining storage merits a second-machine measurement before changing the language or compiler. [Fixture and compiler baseline](../../README.md)

| One change | Baseline wall | Candidate wall | Paired wall ratio (95% interval) | Baseline / candidate CPU | Paired CPU ratio | Baseline / candidate retired instructions |
|---|---:|---:|---:|---:|---:|---:|
| Retain the output buffer after each full batch | 10.727 ms | 10.602 ms | 0.976 (0.962–0.998) | 6.396 / 6.028 ms | 0.930 | 84.05 / 80.58 million |
| Reserve space once per assembled row | 10.809 ms | 10.671 ms | 0.998 (0.988–1.023) | 6.470 / 6.092 ms | 0.959 | 83.79 / 81.50 million |
| Print each of the four row pieces directly | 10.643 ms | 13.959 ms | 1.342 (1.304–1.362) | 6.357 / 9.438 ms | 1.451 | 83.74 / 151.03 million |

The wall and CPU times are medians. Ratios are medians of the 48 paired candidate/baseline observations. Each row has its own baseline. Identical baseline copies produced paired wall ratios of 1.010 (0.976–1.025) for reuse, 0.995 (0.980–1.020) for row assembly and 1.009 (0.992–1.032) for direct printing. The small wall-time change for reuse is comparable to the variation in the identical-binary control. Median peak RSS fell from 12,042,240 to 11,960,320 bytes with reuse and to 11,747,328 bytes with direct printing. With row assembly, median RSS was 12,091,392 bytes and its paired ratio was 1.000. The experiments measured each change independently. [Reuse observations](macos-arm64-reuse.json) · [Row-assembly observations](macos-arm64-row.json) · [Direct-print observations](macos-arm64-direct.json)

## What changed

- **Reuse.** In the emitted C, the fixture owns one mutable output string. Its full-batch print consumes a borrowed pointer and length synchronously. The patch resets the logical length and retains the allocation. Each append still checks available capacity and exclusive ownership, each slice and arithmetic operation uses its original checks, and the function drops the owner on exit. A separately instrumented build checked that the string was uniquely owned with adequate room on each full flush. Both programs appended 1,052,632 pieces and flushed 176 full batches. Calls to the output’s growth helper fell from 2,300 to 13. The last full batch had capacity 98,312 in both runs. Counts measure helper calls and do not imply an equal number of operating-system allocations. The native patch applies only to this local owner. [Generated-C patch](reuse.patch)
- **Reserve once per row.** The native variant computes the original text slice, two checked subtractions and padding slice in order. It keeps the diagnostic sites, chooses the same first/last-line markers and commits the row only after all four checks finish. It then checks unique capacity once, uses the stock growth policy, copies disjoint literal/input spans with the existing text-copy helper and releases batches as before. Each row has at most 44 bytes and the buffer starts each row below 65,536 bytes, bounding the new length arithmetic. General appends went from 1,052,632 to zero, replaced by 263,158 row appends. Growth-helper calls fell to 2,123. Both versions issued 184 print calls with 176 full batches. The copies depend on this fixture’s separate input and output storage. Deferring allocation until after the checks also changes when an allocation failure could occur. A general compiler rewrite would need to preserve aliasing, failure and output behavior. [Generated-C patch](row.patch)
- **Direct printing.** In ordinary Krait, each row prints its prefix, text, padding and suffix with the existing buffered stdout API. This removed all 1,052,632 body appends and all 2,300 growth-helper calls. Calls to the print helper rose from 184 to 1,052,639. The runtime buffers stdout, so the count measures calls inside the process. The change makes partial output observable earlier and is confined to this benchmark variant. [Krait source patch](direct.patch)

## Reproduce

From the repository root on macOS with Apple Command Line Tools and the cowsay 3.03 checkout used by the parent benchmark, run the following commands. Each writes a new result file. Add `--verify-only` to check the outputs and deterministic work counts alone. [Perl checkout and hashes](../../README.md) · [Runner](probe.py)

```sh
cargo build --release --locked
probe=benchmarks/comparison/cowsay/experiments/output/probe.py
python3 -B "$probe" reuse --krait target/release/krait --oracle /tmp/cowsay-3.03 --result /tmp/cow-reuse.json
python3 -B "$probe" row --krait target/release/krait --oracle /tmp/cowsay-3.03 --result /tmp/cow-row.json
python3 -B "$probe" direct --krait target/release/krait --oracle /tmp/cowsay-3.03 --result /tmp/cow-direct.json
```

The December 30 runs used Krait 0.4.0, Apple Clang at `-O2`, system Perl 5.34.1 and a shared, unpinned Apple M5 Pro. Preparation checked 52 width/word/batch cases and the full corpus against the pinned Perl script and cow file, for both the baseline and the candidate. Each full output had 11,579,163 bytes. Instrumented builds also matched that output. The timed binaries contain no counters. Compiled diagnostics can embed source paths, so use the recorded input and output hashes and compiler identity for comparisons across checkout locations. [Original fixture record](../../macos-arm64.json)

Each run warmed all three binaries three times. Each six-round block included every order of the baseline, its byte-identical copy and the candidate, shuffled with seed 20261230. A fresh process read from a regular file and wrote to `/dev/null`. Elapsed time included launch, rendering and exit. CPU time is child user plus system time from `wait4`. Six separate alternating pairs collected hardware counters with `/usr/bin/time -l`. The raw records also include six empty-input launch controls and the medians' 95% intervals from resampling paired ratios 5,000 times (seed 36495). These intervals describe variability within a single session on this host.
