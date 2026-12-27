# Three real programs

Small benchmarks say little about work. These three programs do what people write programs
for, in Krait alone: no C of their own, no framework.

| Program | Lines | What it does |
|---|---:|---|
| [server.kr](../benchmarks/real/server.kr) and [http.kr](../benchmarks/real/http.kr) | 762 | a JSON API over HTTP with SQLite behind it |
| [gunzip.kr](../benchmarks/real/gunzip.kr) | 412 | unpacks gzip files |
| [stations.kr](../benchmarks/real/stations.kr) | 197 | the lowest, mean and highest value of each name in 50 million lines, on any number of cores |

The last two are measured against the same program in C and in safe Rust, with the same steps
and tables, and the first against what people write such an API with. Nothing is timed before
all versions have given the same result.

Krait checks every index and every addition while a program runs, unless it has proved that
the check is not needed. Rust checks the indexes. With `overflow-checks=on` it checks what
Krait does, so that row is the fair one to compare with.

Measured on an Apple M5 Pro with 18 cores, with
Apple Clang 21, Rust 1.98.1, Node.js 24.22.2 and Bun 1.4.2.
Times are medians of 7 runs, and requests of three rounds of 3 seconds each.

## A JSON API with SQLite

```sh
cd benchmarks/real
krait build server.kr --link sqlite3 -o server && ./server 8080 4 items.db
curl -d '{"name":"Tea","price":450}' localhost:8080/items      # {"id":1,"name":"Tea","price":450}
curl 'localhost:8080/items?from=1&limit=20'                    # {"items":[{"id":1, ...}]}
```

Requests per second with one process and 64 connections, and the time within which 99 of 100
were answered:

| | Krait | Node.js | Bun |
|---|---:|---:|---:|
| `GET /health` | 106,321 (1.2 ms) | 82,347 (1.5 ms) | 84,350 (1.5 ms) |
| `GET /items/ID` | 84,169 (1.5 ms) | 65,052 (1.9 ms) | 63,743 (2.0 ms) |
| `GET /items`, 20 of them | 56,166 (2.2 ms) | 41,528 (2.9 ms) | 49,530 (2.5 ms) |
| `POST /items` | 47,510 (2.7 ms) | 40,545 (2.9 ms) | 37,602 (3.3 ms) |
| Memory | 8 MB | 125 MB | 98 MB |
| First answer after the start | 18 ms | 50 ms | 29 ms |

The Krait server spends between 80 and 98% of its time in the kernel, sending and receiving, and
less than 2% in its own code. So the table says that Krait adds next to nothing to that work, not
that it computes so much faster. Node.js and Bun bring a server that can do more: requests in
chunks, TLS and the like.

**No request can stop the part that reads requests.** `http.kr` is proved never to read
outside the buffer, never to overflow and never to break a contract, whatever arrives:

```sh
$ krait check http.kr --lib --no-traps --require-proved --allow-effects none
http.kr: ok
  contracts: 34 proved, 0 checked at run time, 6 assumed (requires)
  functions with `ensures`: 4 of 8
  places that may stop with an error: 0
  effects: none
```

It took 12 lines of contracts and one loop invariant in 143 lines. That it also reads
requests *correctly* is tested: random and broken ones, 20,000 in each run of the tests,
against a second reader in Python.

In the rest of the server an error is still possible. It ends one worker, which is a process
of its own, and the first process starts another.

## Unpacking gzip

200 MB of source code out of 52 MB:

| | Time | Compared with C | Memory |
|---|---:|---:|---:|
| Krait | 458 ms | 1.08 | 55 MB |
| Rust, with overflow checks | 452 ms | 1.06 | 55 MB |
| Rust (`-O`) | 440 ms | 1.03 | 55 MB |
| C (`-O2`) | 426 ms | 1.00 | 55 MB |
| `gzip` of the system | 160 ms | 0.37 | 1 MB |

What is left between Krait and C are the overflow checks: without them (`--no-check`) Krait
takes 426 ms. The `gzip` of the system is 2.9 times as fast, because it takes several symbols in
one step and has been tuned for decades. The program here is the plain one, in all three
languages.

A broken file gives a message and never a crash. The tests cut files short, change bytes and
make up files, about 500 in each run.

## Statistics over 50 million lines

Lines such as `Hamburg;-12.3`, 712 MB of them, on one core:

| | Time | Compared with C | Memory |
|---|---:|---:|---:|
| Krait | 921 ms | 1.16 | 4 MB |
| Rust, with overflow checks | 899 ms | 1.13 | 4 MB |
| Rust (`-O`) | 820 ms | 1.03 | 4 MB |
| C (`-O2`) | 792 ms | 1.00 | 3 MB |

And on all 18 cores:

| | Time | Compared with C | Memory |
|---|---:|---:|---:|
| Krait | 86 ms | 1.15 | 29 MB |
| Rust, with overflow checks | 84 ms | 1.12 | 27 MB |
| Rust (`-O`) | 78 ms | 1.04 | 27 MB |
| C (`-O2`) | 75 ms | 1.00 | 27 MB |

The way one writes it in Python, with a dictionary, takes 1.16 s for a tenth of the
lines, and Krait 107 ms.

**What a broken line does.** The program relies on a `;` in each line. Given a file without
one, the C version reads on past the end of its memory until the system stops it:

```
$ ./stations_c broken.txt
Bus error: 10
$ ./stations_krait broken.txt
runtime error[E_RUNTIME_BOUNDS] (bounds) in `Table::read_lines`: index 1048576 out of bounds for buffer of length 1048576
  --> benchmarks/real/stations.kr:88:31
```

## What this does not show

- One machine and one system. The programs and their tests also run on Linux, where nothing
  was measured.
- The API has no TLS, no HTTP/2 and no requests in chunks. Put it behind a proxy.
- Proofs know nothing of what is in a `Vec` or a `Map`, so code that uses these keeps its
  checks. That is why the reader of requests is a file of its own.

## Do it yourself

```sh
cargo build --release
python3 benchmarks/real/bench.py                       # everything; about 5 minutes, 1 GB of data
python3 benchmarks/real/bench.py gunzip --megabytes 50
python3 tests/real_test.py                             # the tests of these programs
```

[results.json](../benchmarks/real/results.json) has the numbers of this page, and the sizes and
build times of the programs.

The [CommonMark renderer](../examples/commonmark/README.md) renders this documentation and compares
its HTML, running time and peak memory with the C and Blood renderers.
