# Interactive fuzzy picker

Build from the Saanru checkout on macOS or Linux. Linux needs the wide ncurses headers. The executable reads one candidate per line from a file or standard input. Its UI uses the controlling terminal and writes the selected line to stdout.

```sh
saanru build examples/picker/src/main.snru -o /tmp/picker
git ls-files | /tmp/picker
git ls-files | /tmp/picker -f 'compiler !test'
/tmp/picker --file candidates.txt -q 'main'
python3 -B examples/picker/check.py --compiler target/release/saanru
```

Type to filter. Use the arrows, Page Up/Down, Home/End, clicks and the wheel to move. Return accepts the selected line. Escape or Ctrl-C cancels. Ctrl-U clears the query. Bracketed paste edits the query. In a shell the exit statuses are 0 for matches or selection, 1 for an empty result, 2 for usage or input errors, and 130 for cancellation.

The matcher accepts subsequences, whitespace-separated required terms and inverse substring terms. `--exact` uses substrings for every positive term. `--no-sort` preserves input order. It reads the entire candidate list before displaying the first screen. The matcher compares non-ASCII scalars literally. Extended fzf anchors, alternation, previews, multiselect, file traversal and key rebinding are outside this example's interface. [Matcher package](../../registry-saanru/fuzzy/0.2.0) · [Terminal package](../../registry-saanru/terminal/0.2.0)

## Comparison

`compare.py` runs the four upstream bfzf queries with regular-file stdin over 100,000 paths from Blood commit `2d107f137191b2c89b36998034017627a48fbf34`. It requires byte-identical Saanru/bfzf output and equal exit codes on every sample. fzf has its own ranking, so its filter check compares the full multiset including duplicates. The interactive workload uses exact substring matching in source order. Each of four edits changes all ten visible candidates on a 12×60 PTY. The driver verifies each row and the final selected record, replies to terminal capability queries, and checks terminal mode restoration.

```sh
python3 -B examples/picker/compare.py /tmp/picker /path/to/bfzf /path/to/fzf /path/to/blood --runs 5
```

The initial implementation measurements below used an Apple M5 Pro, macOS 27.3 arm64, Saanru 0.5.1, bfzf built with Blood v0.0.29 in release mode and the fzf 0.77.0 release executable. Each program had one warm-up and five interleaved measured runs. The host had other build work in progress.

| Filter query | Matches | Saanru ms | bfzf ms | fzf ms |
|---|---:|---:|---:|---:|
| instclose | 0 | 37.0 | 20.3 | 39.5 |
| cli_verdict | 45 | 38.5 | 19.6 | 29.6 |
| test | 46,090 | 152.1 | 22.1 | 262.3 |
| compiler blood !test | 15,719 | 166.3 | 22.2 | 98.6 |

| Interactive trace | Krait | fzf |
|---|---:|---:|
| Start to first visible candidate, median | 33.35 ms | 33.68 ms |
| Input to all ten updated result rows, p50 / p99 | 0.220 / 7.655 ms | 0.368 / 1.334 ms |
| PTY output, median bytes | 1,282 | 5,172 |
| Steady / peak process RSS, median bytes | 5,095,424 / 5,160,960 | 9,437,184 / 9,453,568 |

There were 20 edit measurements per program. The nearest-rank p99 is the largest observed sample. Both wrote zero idle bytes and accumulated zero measurable CPU time in a 250 ms idle window (`ps` resolution 10 ms). Executable sizes were 463,616 bytes for Krait, 1,132,366 bytes for bfzf, and 5,632,479 bytes for fzf, excluding dynamic libraries. The tools draw different prompt decorations. The timings include process startup and rendered PTY output where applicable. [Samples](measurements-macos.json) · [Upstream workloads](https://github.com/anomalyco/blood/tree/v0.0.29/bench/tui-stack)

## Scoring profile and follow-up

The first implementation updated two dynamic-programming rows for every query position, for every character on every line that passed its subsequence prefilter. Sampling the `compiler blood !test` query on eighteen copies of the corpus captured 1,310 of 1,480 application-thread samples in the fuzzy filter, including 1,171 directly in its compiled body. Turning off sorting still left most of the cost on the two high-match queries.

The matcher now indexes the positions of each ASCII query character. A matching position records its latest score and the best previous score plus the position where it ended. This preserves the affine gap penalty while skipping all unrelated query positions. The CLI retains its original line reader. A paired experiment with 64 KiB line splitting showed no repeatable gain on the two high-match queries.

Nine interleaved runs per program on the same Mac produced these medians. The before and after executables were rebuilt with the same working-tree compiler and default optimization. Background compiler work and an Android emulator were active. The original five-run session above remains a separate measurement.

| Query | Original matcher ms | Revised matcher ms | bfzf ms | fzf ms |
|---|---:|---:|---:|---:|
| instclose | 29.87 | 30.11 | 15.66 | 22.01 |
| cli_verdict | 27.40 | 27.50 | 13.81 | 21.37 |
| test | 93.79 | 80.14 | 42.40 | 213.90 |
| compiler blood !test | 148.08 | 66.08 | 39.03 | 122.05 |

The revised matcher used 14.5% and 55.4% less elapsed time on the two high-match queries. The two low-match queries were within 1% of their original medians. bfzf retained the lowest median on all four. The rebuilt executable grew from 96,632 to 114,048 bytes. Reproduce with the comparison command above plus `--before /path/to/previous/picker --runs 9`. The checks require the same ordered stdout and exit status for both Krait binaries and bfzf. A separate small exhaustive oracle enumerates every subsequence embedding for repeated letters, gaps, case folds and Unicode characters. [All samples, hashes and interactive traces](measurements-scoring-macos.json)
