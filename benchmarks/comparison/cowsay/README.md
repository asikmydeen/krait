# Width-40 ASCII prose

This benchmark compares a checked Krait program with Tony Monroe’s Perl cowsay
3.03. Both read the same regular file through stdin and print the default cow.
The Krait program handles one ASCII paragraph with a single space between
words, the default face and a width of 40. Perl’s Text::Wrap reserves one
column, so the text occupies up to 39 columns. The fixture repeats a short
piece of prose to make exactly 10,000,000 bytes. The program derives the line
breaks and balloon width from stdin. [Krait source](main.kr) ·
[Input generator and driver](measure.py) ·
[Default cow, copyright 1999 Tony Monroe](https://github.com/cowsay-org/cowsay/blob/38fed456fa0a343468fda5ace1aec8a9d7208d20/cows/default.cow) ·
[Upstream license](https://github.com/cowsay-org/cowsay/blob/38fed456fa0a343468fda5ace1aec8a9d7208d20/LICENSE)

Run the following commands from the Krait repository. The driver verifies the
two files used from the Perl checkout by hash. It checks empty, single-line,
long-word and wrapping cases, then compares the complete output on the timed
fixture. Each timed command starts a fresh process and writes to `/dev/null`.
Ten pairs alternate which implementation starts first. Compilation, fixture
generation and the byte comparison occur outside the timer.

```sh
cargo build --release --locked
git clone --branch cowsay-3.03 --depth 1 https://github.com/cowsay-org/cowsay /tmp/cowsay-3.03
python3 -B benchmarks/comparison/cowsay/measure.py \
  --krait target/release/krait --oracle /tmp/cowsay-3.03
```

The current native Unix renderer reads input in 64 KiB chunks. A 39-column row
settles the balloon width, allowing it to start writing. Until then it tracks
the widest row and replays the unresolved prefix from the original stdin offset
on a stable seekable file. For a pipe it writes that prefix to an anonymous
temporary file. Both paths switch to live input when the width settles. A late
read error may follow already emitted rows. The driver covers nonzero original
offsets, bounded prefix spooling and exhausted temporary storage. To replay the
historical whole-input benchmark, pass
`--source benchmarks/comparison/cowsay/experiments/baseline/main.kr` to the driver.
[Historical source](experiments/baseline/main.kr)

On December 30, 2026, both original programs produced the same 11,579,163 bytes.
Krait 0.4.0 at `bc12cfdf` with its default `-O2` checked build took a median
15.49 ms (10.51–26.10 ms). Perl cowsay took 1,526.98 ms (1,516.13–1,593.58
ms). The median of the ten paired Perl-to-Krait elapsed-time ratios was
98.41. This shared macOS 27.3 machine had 18 logical CPUs without core
pinning. [Raw samples and artifact hashes](macos-arm64.json)

The Blood post reports bcowsay 0.1.0 and Perl 5.38.2 running on one pinned AMD
EPYC 9554P core on Linux, with 13.38 MB of output. Its image supplies no
download link or input digest for the prose, bcowsay executable or source.
The local comparison uses different prose, macOS, an Apple M5 Pro and Perl
5.34.1. Establishing Krait–bcowsay parity requires both executables to run on the
same input and machine and produce the same bytes. [Blood post](https://x.com/kitlangton/status/2138057562931220739) ·
[Original chart](https://pbs.twimg.com/media/Havn-zxbQAAF1Da.jpg?name=orig)

## Why the two speedup figures differ

| Measurement | Krait experiment | Blood’s published experiment |
|---|---:|---:|
| Native program | 15.49 ms | 5.72 ms |
| Perl cowsay 3.03 | 1,526.98 ms | 6,740 ms |
| Median paired Perl/native ratio | 98.41× | 1,224× |
| Bytes of output | 11,579,163 | 13.38 MB |
| Host | Apple M5 Pro, macOS arm64, unpinned | EPYC 9554P, Linux x86-64, one pinned core |

The Perl baseline alone took 4.41× as long in the published run. Dividing the native times gives 2.71, but changes the input, CPU, OS and pinning at once. Neither quotient measures the effect of changing languages. Each headline is a median of paired ratios, which can differ from dividing the two displayed medians. [Local wall-time samples](macos-arm64.json) · [Blood chart](https://pbs.twimg.com/media/Havn-zxbQAAF1Da.jpg?name=orig)

### What accounts for the work

On the Mac we instrumented the pinned Perl source with monotonic timestamps after its top-level steps. **Wrapping and splitting took 1,465 ms**, a median **96.3% of the measured stage time** in three runs. Building the padded balloon took 50 ms and printing took 3.6 ms. The general-purpose wrapper uses a grapheme-aware regular expression and handles tab expansion and paragraph filling. Cowsay then holds the wrapped lines and a second array of formatted output. The timed stages start after Perl has loaded its modules. The instrumented script produced the same complete output. [Perl cowsay](https://github.com/cowsay-org/cowsay/blob/38fed456fa0a343468fda5ace1aec8a9d7208d20/cowsay#L63-L71) · [Text::Wrap](https://github.com/Perl/perl5/blob/v5.34.1/cpan/Text-Tabs/lib/Text/Wrap.pm) · [Local profile samples and method](macos-arm64-profile.json)

The original Krait fixture read the input into one string. For each line it looks back from byte 39 for a space, appends borrowed spans to a 64 KiB output batch, then flushes each full batch. On this input it can establish the maximum width from the first line. A separate output-checked instrumented build emitted 263,158 balloon rows, flushed 176 full batches and called the string capacity-growth helper 2,300 times. Replacing a flushed batch with a new empty string causes it to grow again. These counts describe library operations, and the growth count does not measure time spent allocating. [Original Krait program](experiments/baseline/main.kr) · [Input runtime](../../../runtime/input.c) · [String growth](../../../src/codegen_c.rs) · [Counter samples](macos-arm64-profile.json)

| Whole-process resources | Native program | Perl |
|---|---:|---:|
| Mac, retired instructions | Krait 84.30 million | 33.73 billion |
| Mac, peak RSS | Krait 11.48 MiB | 173.92 MiB |
| Linux, reported instructions | bcowsay 26.54 million | 86.37 billion |
| Linux, reported peak memory | bcowsay 2.54 MiB | 120.67 MiB |
| Linux, reported syscalls | bcowsay 174 | 4,707 |

The Mac counters are medians from three alternating pairs using `/usr/bin/time -l` on the original executables with regular-file stdin and stdout sent to `/dev/null`. The Linux figures come from the post. Blood’s memory use is consistent with processing the 10 MB input in bounded chunks. The chart gives no trace or source identifying its buffer sizes, wrapping algorithm, vector instructions or compiler flags. Instruction counts include different instruction sets across the two hosts. The public source search covered Blood release v0.0.27, the current development tree and the benchmark repository. [Mac samples, empty-input controls and hashes](macos-arm64-profile.json) · [Original post](https://x.com/kitlangton/status/2138057562931220739) · [Blood development snapshot](https://github.com/anomalyco/blood/tree/72579602c80ae5f85b8baca9ab1403e4ec05ec10) · [Blood benchmarks snapshot](https://github.com/anomalyco/blood-benchmarks/tree/510e46f8465c8fdc10e6c19ef990510a5fadd637)

## What the speedup experiments found

On the same 10 MB prose, the checked Krait renderer took **11.36 ms**, a local size-aware Blood translation **11.48 ms**, and pinned Perl cowsay **1,745.96 ms**. That is **152.44×** for Krait and **152.06×** for Blood against Perl in the same 24 rounds. The paired Krait/Blood elapsed ratio was **0.989** (95% bootstrap interval **0.949–1.028**). Krait used 6.52 ms child CPU and Blood 6.16 ms. Both implementations read to EOF, wrap at the same breaks and buffer the same four spans per row. Krait already sizes regular-file reads. Adding that reservation to the Blood port reduced its median wall time from 13.06 to 11.48 ms and peak RSS from 26.56 to 11.53 MiB. The Krait executable was byte-identical to the earlier 98.41× run. The local port and the published bcowsay are distinct programs. [Comparison, source and reproduction](experiments/blood-control/README.md)

| Change against the existing Krait strategy | Observed result | Decision for implementation |
|---|---|---|
| Retain the output string after each 64 KiB batch | 2,300 → 13 growth calls, 7.0% lower paired child CPU. Wall-time change was small relative to identical-binary variation. | Keep batching. Evaluate a capacity-preserving reset for a uniquely owned string only if another workload benefits. |
| Print all four pieces of each row directly | 34.2% more wall time and 45.1% more child CPU. | Keep pieces in the batch. |
| Reserve once per row and append all four pieces | 4.1% lower child CPU. Paired wall ratio 0.998 (0.988–1.023). | A general compiler change has no demonstrated wall-time payoff here. |
| Read 64 KiB chunks, preserving border width | On public prose, 11.48 → 2.30 MiB peak RSS with wall times of 10.28 and 10.23 ms. On 21-column rows, spooling the entire input raised wall time from 15.29 to 19.37 ms. | Use the bounded reader when memory matters. Try rewinding stable regular files separately and keep a correct pipe fallback. |

For each output experiment, both builds matched the Perl oracle on 53 fixtures. For input handling, 44 fixtures × three executables × file and pipe gave 264 matches. The wall and CPU effects are measured separately and cannot be added. Publishing a comparison with Kit Langton’s bcowsay still requires his executable on the same bytes and machine. Reproducing 1,224× additionally requires the original prose and benchmark settings. [Output probes and raw runs](experiments/output/README.md) · [Chunking and spool tests](experiments/input/README.md) · [Implementation work orders](../../../docs/BLOOD_ISSUE_PLAN.md#performance-work-to-fund)
