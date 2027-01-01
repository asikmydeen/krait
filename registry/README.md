# The registry

`krait install NAME` and `krait search` look here, unless a project names another registry. Each
package has a folder with one folder for each version, such as `router/1.2.0`.

```sh
krait search                # what there is
krait install NAME          # in your project
krait publish --dry-run     # in your package: what would be published
krait publish
```

`krait publish` adds a commit with the package to this repository. If you may not push here, it
prints the commands for a pull request. A version never changes.

[docs/PACKAGES.md](../docs/PACKAGES.md) says what a package needs, and how to have a registry of
your own.

[`audio`](audio/0.1.4/README.md) brings C and Objective-C that is compiled into the program, and is an example of `[link]` for each system.

## UI packages

| Package | Use |
|---|---|
| [editor](editor/0.1.0) | Share a document and undo history between editing sessions with separate selections. |
| [highlight](highlight/0.1.0) | Compute byte ranges to colour Krait source in a pane. |
| [git](git/0.1.0) | Inspect a working tree and produce unified text patches through libgit2. |
| [fuzzy](fuzzy/0.1.0) | Rank text candidates and return their original indices. The terminal picker and Fieldnotes share this matcher. |
| [pty](pty/0.1.0) and [vt](vt/0.1.0) | Start a child on a pseudoterminal, resize it, and project its output into a graphical window. |
| [terminal](terminal/0.1.0) | Read terminal events, draw cells and restore terminal modes after a session. |
| [ui_kit](ui_kit/0.1.0) | Compose a navigation shell, virtualized data table and searchable command palette with desktop and browser styling. |

## How fast they are

Each row is one task: a program with the package, and the same one with a library of each other
language. They all print the same. Time and memory are those of the whole process, the median of 11 runs
(33 for `args`) on an Apple M5 Pro:

| Task | Krait | Rust | Node.js | Python |
|---|---:|---:|---:|---:|
| `json`: read 51 MB, add up, write 28 MB | 234 ms, 470 MB | 362 ms, 779 MB | 371 ms, 574 MB | 833 ms, 534 MB |
| the same with a struct for each object | 136 ms, 110 MB | 166 ms, 175 MB |  |  |
| `csv`: read a million rows, write half of them | 58.4 ms, 2 MB | 90.4 ms, 2 MB | 616 ms, 794 MB | 502 ms, 16 MB |
| `args`: one start of a program | 7.8 ms, 2 MB | 7.9 ms, 2 MB | 33.6 ms, 50 MB | 26.8 ms, 16 MB |
| `dates`: read, move and write a million times | 155 ms, 2 MB | 245 ms, 4 MB | 2,608 ms, 130 MB | 1,599 ms, 16 MB |
| `sqlite`: write and read 500,000 rows | 174 ms, 19 MB | 217 ms, 19 MB | 471 ms, 117 MB | 478 ms, 37 MB |

- Rust: `serde_json`, `csv`, `clap`, `chrono` and `rusqlite`. Node.js 24.22: `JSON`, `papaparse`, `parseArgs`,
  `dayjs` and `node:sqlite`. Python 3.12: `json`, `csv`, `argparse`, `datetime` and `sqlite3`.
- The first row for `json` makes a `Value` of the text, like that of `serde_json`. In the second one the program
  in Rust derives `Deserialize` and `Serialize`, and the one in Krait has a function for each struct, with a
  `json::Reader` and a `json::Writer`.
- `csv` copies the fields as they are in the file, with `line_of`. With a text for each of them it takes 81 ms.
  On Linux with x86-64 the first takes 54% to 63% of the time of Rust, and the second 74% to 84%, on five
  processors of AMD and Intel. [Its README](csv/0.1.4/README.md#speed) says for which rows that is different.
- For `args` nearly all of the time is the start of the process: an empty program in C takes about as long.
- The programs for `dates` read one line after the other, the one in Krait with a
  [`Reader`](../docs/STDLIB.md#stdio). Before, those in Krait and Rust had all of the file in memory, and needed
  27 MB and 29 MB.
- Krait is built with `krait build`, and Rust with `cargo build --release`, both without other flags.

These are `json` 0.2.2, `csv` 0.1.4 and version 0.1.2 of the others, with the Krait that comes after 0.3.1. The
machine had other work to do: most programs of all four languages took 10% to 25% longer than in the measurement
before, with Krait 0.2.3. With Krait 0.2.2 `json` needed 550 MB, and 122 MB with a struct for each object. With
Krait 0.2.1 and the packages of that time the second needed 212 MB, and `csv` 6 MB. With Krait 0.2.0 `json` took
400 ms, `csv` 279 ms, `dates` 216 ms and `sqlite` 220 ms.
`python3 benchmarks/packages/bench.py` runs all of it again. It leaves out what is not installed, and gets the
crates with cargo and the packages with npm. All numbers are in
[results.json](../benchmarks/packages/results.json).
