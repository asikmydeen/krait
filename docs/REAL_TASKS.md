# Three real programs

Small benchmarks say little about work. These three programs do what people write programs
for, in Saanru alone: no C of their own, no framework.

| Program | Lines | What it does |
|---|---:|---|
| [server.snru](../benchmarks/real/server.snru) and [http.snru](../benchmarks/real/http.snru) | 762 | a JSON API over HTTP with SQLite behind it |
| [gunzip.snru](../benchmarks/real/gunzip.snru) | 440 | unpacks gzip files |
| [stations.snru](../benchmarks/real/stations.snru) | 197 | the lowest, mean and highest value of each name in 50 million lines, on any number of cores |

The last two are measured against implementations in C and safe Rust, and the first against
what people write such an API with. All versions have to give the same result before timing.

Saanru checks every index and every addition while a program runs, unless it has proved that
the check is not needed. Rust checks the indexes. With `overflow-checks=on` it checks what
Saanru does, so that row is the fair one to compare with.

Measured with Krait before the rename on an Apple M5 Pro with 18 cores, with
Apple Clang 21, Rust 1.98.1, Node.js 24.22.2 and Bun 1.4.2.
Times are medians of 7 runs, and requests of three rounds of 3 seconds each.

## A JSON API with SQLite

```sh
cd benchmarks/real
saanru build server.snru --link sqlite3 -o server && ./server 8080 4 items.db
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
less than 2% in its own code. So the table says that Saanru adds next to nothing to that work, not
that it computes so much faster. Node.js and Bun bring a server that can do more: requests in
chunks, TLS and the like.

**No request can stop the part that reads requests.** `http.snru` is proved never to read
outside the buffer, never to overflow and never to break a contract, whatever arrives:

```sh
$ saanru check http.snru --lib --no-traps --require-proved --allow-effects none
http.snru: ok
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

The original byte-at-a-time implementation unpacked 200 MB of source code from 52 MB.

| | Time | Compared with C | Memory |
|---|---:|---:|---:|
| Krait | 458 ms | 1.08 | 55 MB |
| Rust, with overflow checks | 452 ms | 1.06 | 55 MB |
| Rust (`-O`) | 440 ms | 1.03 | 55 MB |
| C (`-O2`) | 426 ms | 1.00 | 55 MB |
| `gzip` of the system | 160 ms | 0.37 | 1 MB |

The original Krait program took 426 ms with `--no-check`. The system `gzip` took 160 ms.

### Copying matches in chunks

A DEFLATE match copies bytes from earlier output. At a distance of one byte, each new byte
becomes the source of the next. Saanru now copies short distances forwards one byte at a time.
At distances of at least 16 bytes it reads a whole 16-byte chunk before writing it. The
output buffer has 15 spare bytes for the last chunk. Only the requested length enters
the checksum, output stream and history of the next match.

On December 31, 2026, four executables unpacked the same 13,184,172 bytes into
48,000,000 bytes on a shared 18-core Apple M5 Pro, macOS 27.3. After two warmups,
each ran once in each of 16 interleaved rounds. Each order had a reverse order.
Wall time includes startup and writing a file. The output digest was checked after
each timer stopped. The final run followed the macOS and Linux validation suites.

| Implementation | Median wall time | Median CPU time | Median peak RSS |
|---|---:|---:|---:|
| Krait before, source from 0.5.0 | 136.4 ms | 127.5 ms | 16.17 MB |
| Krait with proved match ranges | 111.6 ms | 102.0 ms | 16.17 MB |
| C (`cc -O2`) | 123.1 ms | 116.9 ms | 15.94 MB |
| Rust (`rustc -O -C overflow-checks=on`) | 136.2 ms | 127.2 ms | 16.24 MB |

Both Krait programs were rebuilt with the same compiler and ordinary checked
build flags. The final Krait decoder finished sooner than its predecessor in
all 16 rounds. Median elapsed time fell 18.2%. The input came from
`bench.sources(48)` at `3914efb`, compressed at gzip level 6 with mtime 0.
The C and Rust programs used Apple Clang 21 and Rust 1.98.1. An earlier
16-round session measured the first chunk-copy implementation, before its
caller proved the destination and distance bounds.
[Final samples, binary identities and file digests](../benchmarks/real/gunzip-match-solver-free-macos-arm64.json) · [First implementation](../benchmarks/real/gunzip-match-macos-arm64.json)

In a separate two-tool comparison on the same 48,000,000-byte output, the
median was 72.4 ms for Apple gzip 487.60.2 and 126.6 ms for final Krait. That
comparison used two warmups, 16 balanced rounds, matching output digests and
`/usr/bin/gzip -dc INPUT.gz`. The repository harness also compared a freshly
generated corpus with `python3 benchmarks/real/bench.py gunzip --megabytes 48 --runs 5 --json /tmp/gunzip.json`.
[Same-input system gzip samples](../benchmarks/real/gunzip-system-frozen-macos-arm64.json) · [Repository harness run](../benchmarks/real/gunzip-48mb-macos-arm64.json)

The match helper has 15 proof obligations, covering its arithmetic, bounds and loop invariant.
The decoder rejects nonpositive lengths and distances, unavailable history and insufficient
destination space before the call. Those guards prove the helper's entry contract without
starting an external solver. These commands replay the source evidence and check the
lowered operations in generated C.

```sh
saanru proofs benchmarks/real/gunzip.snru -o /tmp/gunzip-proofs.json
saanru proofs benchmarks/real/gunzip.snru --verify /tmp/gunzip-proofs.json
saanru build benchmarks/real/gunzip.snru --emit-c /tmp/gunzip.c -o /tmp/saanru-gunzip
python3 tools/check_lowering.py /tmp/gunzip.c /tmp/gunzip-proofs.json
```

The tests cut files short, change bytes and make up files, about 500 in each run. They check
that spare bytes cannot satisfy a distance beyond the logical history, alongside exact matches at
the 16-byte chunk, 32 KiB window and flush boundaries.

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
$ ./stations_saanru broken.txt
runtime error[E_RUNTIME_BOUNDS] (bounds) in `Table::read_lines`: index 1048576 out of bounds for buffer of length 1048576
  --> benchmarks/real/stations.snru:88:31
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

[results.json](../benchmarks/real/results.json) has the original 200 MB gunzip, server and
stations measurements, with the sizes and build times of the programs.

The [CommonMark renderer](../examples/commonmark/README.md) renders this documentation and compares
its HTML, running time and peak memory with the C and Blood renderers.
