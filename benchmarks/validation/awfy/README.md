# Native runtime comparison

The Sieve and Mandelbrot algorithms come from the multi-language *Are We Fast Yet?* suite. The Krait ports run with ordinary contract, bounds and arithmetic semantics. Each peer uses its upstream implementation and verification method. The driver invokes one verified workload per process and measures wall time and peak resident memory with hyperfine 2.0.0. This is a project adaptation of two workloads. The upstream performance harness uses a different timing protocol. [Pinned suite](https://github.com/smarr/are-we-fast-yet/tree/18be3568b637d26f84fb6b2d2aa108436cd7cfb9) · [hyperfine](https://github.com/sharkdp/hyperfine/releases/tag/v2.0.0) · [Attribution](NOTICE.md)

From the Krait checkout, with Node and clang++ on PATH, use an empty scratch directory for the upstream checkout. Use the same CPython executable for the driver and the benchmark. Build time is excluded.

```sh
git clone https://github.com/smarr/are-we-fast-yet /tmp/awfy
git -C /tmp/awfy checkout --detach 18be3568b637d26f84fb6b2d2aa108436cd7cfb9
cargo build --release --locked
python3.12 -B benchmarks/validation/awfy/run.py --krait target/release/krait \
  --awfy /tmp/awfy --hyperfine "$(command -v hyperfine)" --rounds 8
```

Sieve counts the 669 primes among the first 5,000 integers on each of 100 evaluations. Mandelbrot computes a 220 × 220 image with up to 50 iterations per point and verifies the checksum 639352. Krait's interpreter separately checks one Sieve evaluation and a 30 × 30 Mandelbrot image. Krait uses its default signed integer type (i64) and C++ uses the upstream i32. Both frontends target native code at -O3. C++ uses -ffp-contract=off.

The driver runs all implementations once to check outputs, then rotates their order across eight rounds. Every timed process starts fresh. The measurements include program and VM startup, module loading, actual computation and checksum validation. Peak RSS is the high-water mark for that process. Already resident file pages, host background load and JIT warmup within a process can affect the results. The eight individual wall-time and memory samples are retained for each combination. These measurements do not estimate steady-state throughput or allocator live bytes. [Recorded samples](results.json)
