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
| `json`: read 51 MB, add up, write 28 MB | 221 ms, 550 MB | 310 ms, 781 MB | 321 ms, 574 MB | 754 ms, 533 MB |
| the same with a struct for each object | 126 ms, 122 MB | 148 ms, 175 MB |  |  |
| `csv`: read a million rows, write half of them | 60.0 ms, 2 MB | 86.2 ms, 2 MB | 535 ms, 793 MB | 442 ms, 16 MB |
| `args`: one start of a program | 6.2 ms, 2 MB | 6.6 ms, 2 MB | 29.8 ms, 50 MB | 23.4 ms, 16 MB |
| `dates`: read, move and write a million times | 139 ms, 27 MB | 201 ms, 29 MB | 2,227 ms, 435 MB | 1,391 ms, 16 MB |
| `sqlite`: write and read 500,000 rows | 160 ms, 19 MB | 201 ms, 19 MB | 417 ms, 117 MB | 430 ms, 36 MB |

- Rust: `serde_json`, `csv`, `clap`, `chrono` and `rusqlite`. Node.js 24.22: `JSON`, `papaparse`, `parseArgs`,
  `dayjs` and `node:sqlite`. Python 3.12: `json`, `csv`, `argparse`, `datetime` and `sqlite3`.
- The first row for `json` makes a `Value` of the text, like that of `serde_json`. In the second one the program
  in Rust derives `Deserialize` and `Serialize`, and the one in Krait has a function for each struct, with a
  `json::Reader` and a `json::Writer`.
- `csv` copies the fields as they are in the file, with `line_of`. With a text for each of them it takes 79 ms.
- For `args` nearly all of the time is the start of the process: an empty program in C takes about as long.
- Krait is built with `krait build`, and Rust with `cargo build --release`, both without other flags.

These are `json` 0.2.2, `csv` 0.1.3 and version 0.1.2 of the others, with Krait 0.2.2. With Krait 0.2.1 and the
packages of that time `json` needed 212 MB with a struct for each object, and `csv` 6 MB. With Krait 0.2.0 `json`
took 400 ms, `csv` 279 ms, `dates` 216 ms and `sqlite` 220 ms.
`python3 benchmarks/packages/bench.py` runs all of it again. It leaves out what is not installed, and gets the
crates with cargo and the packages with npm. All numbers are in
[results.json](../benchmarks/packages/results.json).
