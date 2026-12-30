# Cowsay with the same wrapping algorithm in Krait and Blood

Krait took **11.36 ms** and a local Blood translation took **11.48 ms** when both used the size of regular-file stdin to reserve space. Original Perl cowsay took **1,745.96 ms**. All three produced the same 11,579,163 bytes on the public 10 MB fixture. This Blood program was written for the comparison. The author's bcowsay 0.1.0 binary, source and original prose were unavailable. [Local Blood source](main.blood) · [Krait source](../baseline/main.kr) · [Blood's published chart](https://pbs.twimg.com/media/Havn-zxbQAAF1Da.jpg?name=orig)

| Four-way session, 24 rounds | Median process wall ms | Median child CPU ms | Median peak RSS MiB | Median paired Perl/program wall ratio |
|---|---:|---:|---:|---:|
| Krait 0.4.0, existing fixture | 11.36 | 6.52 | 11.48 | 152.44× |
| Blood 0.0.27, growing input buffer | 13.06 | 7.40 | 26.56 | 134.40× |
| Blood 0.0.27, size-aware input buffer | 11.48 | 6.16 | 11.53 | 152.06× |
| Perl 5.34.1 and cowsay 3.03 | 1,745.96 | 1,716.49 | 173.95 | 1.00× |

The paired Krait/Blood elapsed-time ratio was **0.989** with the size-aware Blood reader (95% bootstrap interval **0.949–1.028**). Krait was faster than the growing-buffer version, ratio **0.895** (0.867–0.917). Adding just the file-size reservation to the Blood source cut paired elapsed time by **11.2%** and reduced peak RSS from 26.56 to 11.53 MiB. In six separate alternating-order counter rounds the instruction medians were 84.10 million (Krait), 90.63 million (growing Blood input) and 80.90 million (size-aware Blood input). CPU and instruction medians favor the size-aware Blood port, while whole-process wall times overlap. Empty-input runs include program startup and rendering the empty cow. Their wall medians were 7.23, 7.60 and 7.87 ms respectively. [Raw four-way samples, hashes and controls](macos-arm64-sized.json)

The initial three-way run exposed the input-allocation difference. Over 18 rounds the medians were 11.42 ms for Krait, 12.88 ms for the growing-buffer Blood port and 1,731.31 ms for Perl. It used the same Krait executable and fixture as the earlier ten-pair run that reported **98.41×**. The differing process and Perl times in these shared-host sessions illustrate why a Perl-relative multiplier depends on both programs and the measurement conditions. [Initial three-way samples](macos-arm64.json) · [Original Krait/Perl samples](../../macos-arm64.json)

## What both renderers do

Both native programs read stdin to EOF, look back for a space from column 39, determine the widest row, and append four spans per row to a batch. Both start a fresh batch after it reaches 65,536 bytes. Neither hardcodes the timed input's length, words, line count, line breaks or output. Krait's regular-file reader obtains the byte length with `fstat` and allocates room for an EOF probe before reading. The first Blood port lets `Bytes` grow. The second asks `std.sys.stdin_size()` for a hint and reserves that size plus the 4,096 spare bytes requested by `Stdio.read_in`. It still reads to EOF and uses the growable path for pipes. Both use their own runtime's normal checks, allocator and write calls. [Krait reader](../../../../../runtime/input.c) · [Blood reads and file-size helper](https://github.com/anomalyco/blood/blob/635fdfc3b31d20361847ba01d5da6d3fd8193937/std/sys/host.blood#L370) · [Blood byte buffer](https://github.com/anomalyco/blood/blob/635fdfc3b31d20361847ba01d5da6d3fd8193937/std/bytes.blood#L1552)

## Reproduce

Use Krait at `bc12cfdf59476ae846dc699416b0a573aa28c15e`, the official Blood 0.0.27 toolchain and the pinned cowsay 3.03 checkout. From the Krait repository root run the following with the installed Blood binary on PATH. Omit `--size-control` to repeat the 18-round three-way run. [Toolchain release](https://github.com/anomalyco/blood/releases/tag/v0.0.27) · [Perl fixture setup](../../README.md)

```sh
cargo build --release --locked
python3 -B benchmarks/comparison/cowsay/experiments/blood-control/measure.py \
  --krait target/release/krait --blood "$(command -v blood)" \
  --oracle /tmp/cowsay-3.03 --size-control > /tmp/cow-control.json
```

Both native builds use optimization level 2 with runtime checks. The driver compares each native executable with the pinned Perl source on 32 pipe inputs and the full file before timing. The host was an unpinned, shared 18-core M5 Pro running macOS 27.3. Each timed command starts a fresh process, reads the same regular file and writes to `/dev/null`. Every four-way order occurs once in the 24 rounds, shuffled with seed 74077. Intervals resample paired ratios by round 10,000 times and describe variation within this session. An independent reserved session is needed for a release-level parity claim. [Driver and exact size-control edit](measure.py)

## Revised Krait renderer

To compare the chunked Krait implementation using the same four-way driver, add
`--krait-source benchmarks/comparison/cowsay/main.kr --rounds 24` to the
command above. In the shared-host integration run on the M5 Pro, all native
programs matched the pinned Perl oracle on 32 pipe inputs and the full
10,000,000-byte regular file. The full output was 11,579,163 bytes.

| Implementation | Median wall ms | Median child CPU ms | Median peak MiB |
|---|---:|---:|---:|
| Krait, chunked | 14.96 | 8.39 | 2.75 |
| Local Blood translation | 16.73 | 9.37 | 26.66 |
| Local Blood with file-size reservation | 14.10 | 7.68 | 11.66 |
| Perl cowsay 3.03 | 2,134.50 | 2,024.22 | 173.79 |

The paired Perl/Krait speedup was 142.18×. The paired Krait/size-aware Blood
wall-time ratio was 1.050, with a within-session 95% bootstrap interval of
0.956–1.103. Compiler and regression tests ran concurrently on this host.
[Raw samples, versions, options, hashes and parity results](after-2026-12-30.json)
