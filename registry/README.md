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

## How fast they are

Each row is one task: a program with the package, and the same one with a library of each other
language. They all print the same. Time and memory are those of the whole process, the median of 11 runs
(33 for `args`) on an Apple M5 Pro:

| Task | Krait | Rust | Node.js | Python |
|---|---:|---:|---:|---:|
| `json`: read 51 MB, add up, write 28 MB | 400 ms, 641 MB | 316 ms, 779 MB | 330 ms, 574 MB | 756 ms, 534 MB |
| `csv`: read a million rows, write half of them | 279 ms, 106 MB | 85 ms, 2 MB | 535 ms, 793 MB | 450 ms, 16 MB |
| `args`: one start of a program | 6.6 ms, 2 MB | 6.9 ms, 2 MB | 30 ms, 50 MB | 24 ms, 16 MB |
| `dates`: read, move and write a million times | 216 ms, 133 MB | 203 ms, 29 MB | 2,251 ms, 434 MB | 1,401 ms, 16 MB |
| `sqlite`: write and read 500,000 rows | 220 ms, 19 MB | 204 ms, 19 MB | 421 ms, 117 MB | 433 ms, 36 MB |

- Rust: `serde_json` with a `Value`, `csv`, `clap`, `chrono` and `rusqlite`. Node.js 24.22: `JSON`, `papaparse`,
  `parseArgs`, `dayjs` and `node:sqlite`. Python 3.12: `json`, `csv`, `argparse`, `datetime` and `sqlite3`.
- `csv` is the furthest behind. It has the whole file in memory and makes a text of each field, and the
  crate does neither.
- With a `struct` for each object, `serde_json` takes 151 ms and 175 MB. The package `json` has no such way.

These are `json` 0.2.0 and version 0.1.1 of the others, with Krait 0.2.0.
`python3 benchmarks/packages/bench.py` runs all of it again. It leaves out what is not installed, and gets the
crates with cargo and the packages with npm. All numbers are in
[results.json](../benchmarks/packages/results.json).
