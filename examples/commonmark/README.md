# saanru-mark

A standalone CommonMark 0.31.2 Markdown-to-HTML command written in Saanru. It reads
one UTF-8 document from a file or stdin and writes an HTML fragment to stdout.
The executable contains the parser, renderer and character tables. It has no
Markdown library or interpreter dependency.

Build and run the command from the Saanru checkout.

```sh
cargo build --release --locked
target/release/saanru build examples/commonmark/main.snru -o target/saanru-mark
target/saanru-mark README.md > target/readme.html
printf '# Hello\n' | target/saanru-mark
```

With no file or with `-`, the command reads stdin. Use `--` before a filename
beginning with a dash. The default mode omits raw HTML and suppresses dangerous
link destinations following cmark's default rendering policy. Use `--unsafe-html`
to preserve author-supplied HTML, as the specification examples require.
`--commonmark` explicitly selects the command's dialect. GitHub tables, task
lists and terminal rendering are outside this release.

## Parser

The first pass matches container prefixes, builds the block tree and collects
reference definitions, including definitions appearing after their use. The
second pass resolves inline delimiters, links, code spans and images. The tree
and delimiter stacks use Saanru vectors. Rendering walks the tree iteratively.
The tree holds byte offsets into the normalized input for contiguous paragraphs
and unindented top-level fenced code. Paragraphs that start with a possible
reference definition or have a gap from stripping indentation use owned text.
Rendering writes into an output batch, releases each visited node’s owned text,
and flushes after a completed line at 64 KiB. A single large block can exceed that
threshold. The entire input is validated as UTF-8 before any HTML reaches stdout.
[Block parser](blocks.snru) · [Inline parser](inlines.snru) · [Link syntax](syntax.snru)

The character tables are compiled into the executable. To regenerate them from
the same inputs, run `python3.12 examples/commonmark/gen_tables.py` with CPython
3.12.14. [Text handling](text.snru) · [Data sources and licenses](NOTICE.md)

## Check the output

The official examples are vendored so the test needs no network connection.
The checker compares stdout byte for byte, checks the exit status, and exercises
both file and stdin input. Supplying a cmark 0.31.2 executable also checks this
repository's README and every Markdown file under `docs/` in both HTML modes.

```sh
python3 -B examples/commonmark/check.py target/saanru-mark
python3 -B examples/commonmark/check.py target/saanru-mark --cmark /path/to/cmark
python3 -B examples/commonmark/check.py target/release/saanru --interpreter
```

One regression covers a place where the comparison tools disagree. A line that
starts with two unmatched backticks can still contain two later single-backtick
code spans. saanru-mark and Blood render both spans. cmark 0.31.2 leaves the
second pair literal. All three agree on the official examples and timed documents.
[Code spans in the specification](https://spec.commonmark.org/0.31.2/#code-spans)

## Compare performance

Build cmark 0.31.2 in CMake Release mode and build Blood's bmd from the v0.0.25
source tree with the matching compiler using `blood build --release bmd.main -o bmd`.
Use a normal checked native Saanru build. The driver takes those three executables
and `test/spec.txt` from the cmark source tree. [C source](https://github.com/commonmark/cmark/tree/0.31.2) · [Blood source](https://github.com/anomalyco/blood/tree/v0.0.25/apps/bmd)

```sh
python3 -B examples/commonmark/bench.py --saanru target/saanru-mark \
  --cmark /path/to/cmark --bmd /path/to/bmd --spec-text /path/to/cmark-source/test/spec.txt \
  --rounds 24 --output target/render-times.json
```

The three inputs are the repository README, the CommonMark specification and
16 copies of that specification separated by blank lines. The last is a synthetic
large document. Each run starts a process, reads the file and writes its HTML
to a temporary file. The driver checks every byte after the timer stops. It
uses three warmups per tool and cycles through all tool orders. To include a
previous renderer, add `--baseline /path/to/old/saanru-mark` and use 24 rounds
to exercise all four-tool orders. Peak RSS comes
from the operating system's per-child resource counters, which also report CPU time. The report includes
the input and executable hashes, all raw samples and their medians.

### Measured runs

On December 27, 2026, two sessions ran on an 18-core Apple M5 Pro with 48 GiB
running macOS 27.3. Each session measured 24 runs per tool per input. Each range
below spans the two session medians. The one-minute load averages at the start
and end of the sessions were 29.7 to 28.9, 28.9 to 27.7. These measurements describe a
shared host. [First session](../../benchmarks/commonmark/macos-arm64.json) · [Repeat](../../benchmarks/commonmark/macos-arm64-repeat.json)

| Input | Bytes | Saanru | C | Blood |
|---|---:|---:|---:|---:|
| Saanru README | 10,295 | 7.19–8.60 ms | 7.54–9.05 ms | 7.63–9.41 ms |
| CommonMark specification | 205,025 | 9.00–10.31 ms | 9.82–11.52 ms | 8.64–10.07 ms |
| Specification repeated 16 times | 3,280,430 | 29.90–31.79 ms | 36.76–38.37 ms | 16.24–17.97 ms |
| Large input throughput |  | 98.4–104.6 MiB/s | 81.5–85.1 MiB/s | 174.1–192.6 MiB/s |
| Large input median peak RSS |  | 22.1 MiB | 26.2–26.3 MiB | 3.1 MiB |

The Saanru build used compiler 0.3.1 from a clean copy of commit `8361690`.
cmark used Apple Clang 21.0.0, CMake Release and static libcmark. bmd 0.1.0 used
Blood 0.0.25's release build. The C and Blood sources were the tagged versions
linked above. The Saanru executable was 220,264 bytes.

On December 31 the released Saanru 0.5.0 compiler built two renderers, before and
after the change to copy unindented fenced code in runs. On the repeated spec,
76,976 of 156,126 lines were inside such fences. Both renderers wrote the same
3,655,136 bytes as cmark. On a shared M5 Pro running macOS 27.3, 40 balanced
pairs with piped input took 26.74 and 24.55 ms at the median. With file input,
process CPU time fell from 18.76 to 18.21 ms. The interval for the change in
file elapsed time included zero. The 10,598-byte README showed no consistent
elapsed-time change. [Paired samples](../../benchmarks/commonmark/2026-12-31-fences-paired-macos-arm64.jsonl)

In a separate 24-round comparison on the same Mac, all six orders ran four
times on the 3,280,430-byte file using the options above. Saanru took 23.40 ms
and 13.63 MiB peak RSS, Blood 0.0.28's bmd took 14.49 ms and 3.25 MiB, and
cmark 0.31.2 took 31.40 ms and 26.34 MiB. All 72 outputs matched. [Commands, hashes and samples](../../benchmarks/commonmark/2026-12-31-fences-comparison-macos-arm64.json)

The source-offset change was measured against `d8f5caa` using the released
Saanru 0.5.0 compiler and the same Blood 0.0.28 and cmark 0.31.2 executables.
The shared M5 Pro ran all 24 tool orders once per input. All 288 timed outputs
matched cmark. The table gives medians for the 3,280,430-byte file.

| Renderer | Elapsed | Process CPU | Peak RSS |
|---|---:|---:|---:|
| Saanru at `d8f5caa` | 23.21 ms | 16.10 ms | 13.63 MiB |
| Saanru with source offsets | 22.92 ms | 15.18 ms | 11.66 MiB |
| Blood bmd | 14.32 ms | 8.46 ms | 3.25 MiB |
| cmark | 30.24 ms | 24.64 ms | 26.29 MiB |

At the end of block parsing the tree held 326,048 bytes of owned block text,
down from 2,433,904. Its allocated text capacity fell from 3,617,408 to
468,352 bytes. Both trees had 26,785 nodes. Each node grew from 128 to 136 bytes,
and the renderer now retains the input while writing. Peak RSS fell 14.4%.
On the 10,598-byte README, baseline and candidate elapsed medians were 6.31
and 6.20 ms. Paired elapsed-time differences on both the README and the large
file varied in sign. [Timings, executable hashes and samples](../../benchmarks/commonmark/2026-12-31-block-memory-macos-arm64.json) · [Block and allocation counts](../../benchmarks/comparison/profiles/mark-2026-12-31-block-memory-work.json)

The compact tree keeps each unfinished block’s last child, indentation and delimiter on the parser stack. The first child follows its parent in document order. On the repeated spec, node size fell from 136 to 104 bytes across 32,768 allocated slots. That saves 1,048,576 bytes of arena storage. The parser stack grew from 64 to 256 bytes. Both runs had 26,785 nodes and retained 468,352 bytes of block-text capacity and 90,240 bytes of fence-info capacity. [Retained storage](../../benchmarks/comparison/profiles/mark-2026-12-31-compact-tree-work.json)

Saanru 0.5.1 compiled `dc22a80` and the compact tree with the same bundled standard library. A shared 18-core M5 Pro on macOS 27.3 ran 24 balanced rounds per input with the driver above, Blood 0.0.29 and cmark 0.31.2. Every one of the 288 timed outputs matched cmark. Both HTML modes also matched cmark for all 61 Markdown documents, and all 652 official examples passed.

| 3,280,430-byte input | Elapsed | Process CPU | Peak RSS |
|---|---:|---:|---:|
| Saanru before | 42.77 ms | 22.04 ms | 11.81 MiB |
| Saanru compact tree | 37.71 ms | 21.88 ms | 11.34 MiB |
| Blood bmd | 27.09 ms | 12.75 ms | 3.13 MiB |
| C cmark | 57.68 ms | 33.88 ms | 26.38 MiB |

The one-minute load average went from 235 to 177. Elapsed medians on the frozen 11,974-byte README rose from 45.00 to 84.60 ms and on the single spec from 43.51 to 57.77 ms. The measured improvement is retained storage. A throughput conclusion needs comparable results on an idle host. [Hashes, host load and raw samples](../../benchmarks/commonmark/2026-12-31-compact-tree-macos-arm64.json)

## Inspect the checks

```sh
target/release/saanru contracts examples/commonmark/main.snru
target/release/saanru proofs examples/commonmark/main.snru -o target/mark-evidence.json
target/release/saanru build examples/commonmark/main.snru -o target/saanru-mark --emit-c target/mark.c
python3 -B tools/check_lowering.py target/mark.c target/mark-evidence.json
```

The measured Saanru build proved both explicit text-cursor postconditions. In
the renderer's own source it proved 119 arithmetic and eight bounds obligations.
Another 124 arithmetic and six bounds obligations remained for run time. Across
the full executable, including the standard library, the independent lowering
checker matched 158 omitted checks to their evidence. The specification tests
check Markdown semantics separately.
