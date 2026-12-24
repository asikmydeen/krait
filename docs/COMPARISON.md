# Four native CPU implementations of three u32 maps

The 23 December 2026 run measured wall time, process CPU time and peak resident memory. Each row reports the median of 11 fresh processes per implementation.

## Elapsed milliseconds

| Map | Words | Krait | Bend | Rust | C |
|---|---:|---:|---:|---:|---:|
| intensity | 65,539 | 2.481 | 3.853 | 2.617 | 2.229 |
| intensity | 1,048,576 | 3.352 | 26.666 | 3.436 | 3.476 |
| invert_byte | 65,539 | 2.792 | 4.243 | 2.936 | 2.736 |
| invert_byte | 1,048,576 | 3.635 | 27.806 | 3.945 | 3.736 |
| tone | 65,539 | 2.534 | 4.147 | 2.789 | 2.464 |
| tone | 1,048,576 | 3.620 | 26.244 | 3.633 | 3.710 |

## User and system CPU milliseconds

| Map | Words | Krait | Bend | Rust | C |
|---|---:|---:|---:|---:|---:|
| intensity | 65,539 | 1.331 | 2.749 | 1.374 | 1.153 |
| intensity | 1,048,576 | 1.999 | 24.582 | 2.078 | 1.896 |
| invert_byte | 65,539 | 1.483 | 2.912 | 1.595 | 1.360 |
| invert_byte | 1,048,576 | 2.213 | 25.683 | 2.327 | 2.096 |
| tone | 65,539 | 1.222 | 2.904 | 1.435 | 1.217 |
| tone | 1,048,576 | 2.102 | 23.938 | 2.148 | 2.130 |

## Peak resident memory in MiB

| Map | Words | Krait | Bend | Rust | C |
|---|---:|---:|---:|---:|---:|
| intensity | 65,539 | 1.906 | 6.453 | 2.078 | 1.859 |
| intensity | 1,048,576 | 5.641 | 71.953 | 5.812 | 5.594 |
| invert_byte | 65,539 | 1.906 | 6.453 | 2.078 | 1.875 |
| invert_byte | 1,048,576 | 5.641 | 71.953 | 5.828 | 5.609 |
| tone | 65,539 | 1.891 | 6.453 | 2.094 | 1.875 |
| tone | 1,048,576 | 5.625 | 71.953 | 5.828 | 5.609 |

[Raw samples](../benchmarks/comparison/results.jsonl) preserve execution order within each round as JSON key order.

## Reproduce

From the repository root, use an existing release Krait binary and a local [Bend checkout](https://github.com/bendlang/bend/tree/6dda2093ab084e21529e1906b3d0e55b8b5ebe50) with a clean bend2 subtree.

```sh
python3 -B benchmarks/comparison/compare.py --bend /path/to/bend --rounds 11 > /tmp/comparison.jsonl
```

The [runner](../benchmarks/comparison/compare.py) builds in temporary storage. The recorded run used arm64 Darwin 27.3.0, Python 3.9.6, Bun 1.4.5, the cached Bend compiler at the linked commit, Apple Clang 21 (C11 -O3), rustc 1.100.1 (edition 2021 -O), and Krait 0.1.2 compute with the serial backend. The existing Krait executable's SHA-256 is recorded in each row. It was built from 3cd5567 plus the working tree changes using cargo build --release --locked. Bend used one thread with GPU off.

## Equivalence and checks

Each executable maps a file of aligned little-endian u32 words to the same number of words in order. Inputs are capped at 4 MiB. The [Krait maps](../examples/compute/pixels.kr), compiled C and Rust variants and generated Bend programs implement the following operations.

- `intensity` squares the second byte of each word.
- `invert_byte` subtracts the low byte from 255.
- `tone` computes `(x % 65521)² + 13` without overflow.

The runner reuses the [baseline](../benchmarks/bend/run.py) seeded fixtures, process checker and Bend traversal, extending Bend output packing to all four bytes. Python computes expected bytes directly from input byte positions for the first two maps and unpacked integers for tone. Fixtures cover all second-byte values at 256 words or more and include zero, all ones and the high bit alone at both timed sizes.

Every program passed an untimed check at 0, 1, 31, 257, 65,539 and 1,048,576 words. Each timed size then ran 11 rounds with shuffled language order (seed 42). All 72 preflight and 264 timed outputs matched in full.

## Interpretation

Wall time includes startup, file access, computation, writing and exit. The parent opens redirected streams inside the timer for Krait, Rust and C. Bend opens named files and builds and reverses byte lists. Krait reuses its input for serial maps and uses regular file size as an allocation hint. C uses a static buffer and Rust allocates a vector. Compilation, fixture creation, removing stale output and byte checks are excluded.

CPU time and peak RSS come from wait4 for each child. Peak RSS includes runtime and executable pages. This single session used warm caches without a durable flush or controlled machine load. Small differences can reflect startup and scheduling noise. These closely related maps measure whole-file processing only. They cannot establish kernel throughput, general language rankings, parallel scaling or GPU performance.
