# Reading width-40 cowsay input in chunks

On the 10,000,000-byte prose fixture, reading 64 KiB at a time reduced median peak
RSS by 80% with no measurable change in elapsed time. An equally sized
paragraph made entirely of 21-byte words took about 27% longer through the
bounded-memory path. Both comparisons use the same row formatter.

| Input | Krait variant | Wall ms | Child CPU ms | Peak RSS MiB |
|---|---|---:|---:|---:|
| Prose | Existing benchmark | 10.338 | 6.094 | 11.484 |
| Prose | Matched whole-input renderer | 10.284 | 6.060 | 11.484 |
| Prose | Chunked | 10.228 | 6.045 | 2.297 |
| 21-byte words | Existing benchmark | 15.283 | 10.906 | 11.484 |
| 21-byte words | Matched whole-input renderer | 15.293 | 10.772 | 11.484 |
| 21-byte words | Chunked, temporary file | 19.366 | 14.656 | 2.391 |

The paired median ratio of whole-input time to chunked time was **1.005×**
on prose (95% bootstrap interval 0.992–1.020) and **0.790×** on narrow rows
(0.765–0.820). Each number in the table is a median from 30 fresh processes
on a shared Apple M5 Pro, macOS 27.3, Krait 0.4.0 and Apple clang 21.0.0 at
`--opt-level 2`. Each child reads the same regular file through stdin and
writes to `/dev/null`. Three warmups precede five sets of all six variant
orders, shuffled with seed 65389. Wall time includes launch, child CPU is
user plus system time, and peak RSS comes from `wait4`. The interval
resamples within-block wall-time ratios 10,000 times. The results record
each block in execution order and the SHA-256 digest of every source and
tested output. [Samples and parity results](macos-arm64.json)

## Where the width comes from

The first border depends on the longest wrapped row in the entire input.
Perl reserves one column at `-W 40`, so a complete row of 39 bytes proves
the maximum. When the first chunk contains one, the program can emit the
border and stream the remaining input. It carries up to 41 undecided bytes
across reads so both a final newline and the special last-row delimiter
are handled correctly. The output buffer flushes at the existing 64 KiB
threshold. The whole-input control shares these exact row and output functions.
The original benchmark remains a third control. [Prototype](stream.kr)

If the first read cannot settle the width and stdin has ended, the program
renders that chunk at its measured width. If more input exists it writes the
entire paragraph to an anonymous `tmpfile()`, finishes measuring the width,
rewinds and replays once. This works on a pipe. Peak temporary-file contents
equal the input length on this path, including 9,999,990 bytes in the narrow
test. A 39-byte row discovered late still takes this replay path. The prose
path needs no temporary file.

This native experiment covers one printable ASCII paragraph, single spaces
between words and an optional final newline. The fallback uses Krait's libc
FFI and needs writable temporary storage. A failed input read, temporary
file creation, write, rewind or read returns an error. A stream can already
have emitted complete rows when a late read fails. Holding the whole input
delays output until all input reads succeed. The owned temporary file closes
on exit from its scope. In a separate macOS check, limiting regular files
to 4 KiB in the child and ignoring `SIGXFSZ` forced a fallback write error.
The process exited 1, emitted zero bytes on stdout and reported
`error: cannot write temporary file`.

## Replay

From the repository root, with the pinned Perl source in an available directory,
run the following commands. The script verifies the Perl program and cow file
against the hashes in the benchmark. It writes temporary builds and fixtures
outside the checkout, and prints new results to stdout.

```sh
cargo build --release --locked
git clone --branch cowsay-3.03 --depth 1 https://github.com/cowsay-org/cowsay /tmp/cowsay-3.03
python3 -B benchmarks/comparison/cowsay/experiments/input/compare.py \
  --krait target/release/krait --oracle /tmp/cowsay-3.03 > /tmp/cowsay-input.json
```

Each of 44 fixtures was compared byte-for-byte with pinned Perl cowsay 3.03
through each of the three native builds, first with regular-file stdin and
then with a pipe (264 comparisons). Cases include empty input, optional final
newline, rows and words straddling the read boundary, a maximum reached after
the first chunk, long words, mixed word lengths and both timed corpora.
Use `--check-only` for a functional replay. [Runner](compare.py)
