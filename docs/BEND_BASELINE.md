# Bend 2 intensity baseline

On 23 December 2026 the native Bend and Krait programs matched an independent byte oracle for every tested word. At 1,048,576 pixels the median fresh-process times were 24.316 ms for Bend and 3.707 ms for Krait. **These are whole-file CPU timings.** Bend's byte lists and packing work make this an unsuitable estimate of the difference between arithmetic kernels or GPU backends.

## Reproduce

Use a little-endian Mac with Bun, Python 3.9+, Git, Clang and a Krait binary supporting `compute`. From the Krait root run

```sh
work=$(mktemp -d)
pin=6dda2093ab084e21529e1906b3d0e55b8b5ebe50
git init -q "$work/bend"
git -C "$work/bend" fetch --depth=1 https://github.com/bendlang/bend "$pin"
git -C "$work/bend" checkout --detach "$pin"
python3 benchmarks/bend/run.py --bend "$work/bend" --krait target/release/krait > "$work/run.jsonl"
python3 benchmarks/bend/summary.py < "$work/run.jsonl"
```

The runner verifies HEAD and the clean bend2 subtree, builds both executables in temporary storage and checks every result, including timed runs. The summary prints nearest-rank p50 and p95 in milliseconds followed by the median paired difference. The [recorded rounds](../benchmarks/bend/m5-max.jsonl) preserve execution order within each pair as JSON key order.

## Workload and provenance

- [Original Bend workload](../benchmarks/bend/intensity.bend) for [Krait intensity](../examples/compute/pixels.kr). Each little-endian u32 pixel produces one u32 square of bits 8–15. Bend reconstructs each word, divides unsigned by 256, masks to eight bits and squares. The result fits in 16 bits. Its tail-recursive traversal reverses the accumulated bytes once to restore order.
- [Pinned Bend CLI](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bend2/main.ts), [compiler](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bend2/comp.ts) and [Base](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bend2/base.bend) ran unmodified from a temporary checkout. No upstream implementation or generated binary is bundled.
- [Python oracle](../benchmarks/bend/run.py) selects every fourth byte starting at offset one, squares using Python integers and packs little-endian words. Seeded fixtures cover all 256 green values at sizes of 256 or more, randomized neighboring channels and larger fixtures ending in zero, all ones and the high bit alone. Preflight sizes were 0, 1, 31, 256, 257, 65,539 and 1,048,576. The Bend fixture reader assumes aligned inputs of at most 4 MiB. Use the harness to enforce this domain.
- Apple M5 Max, arm64 Darwin 27.3.0, Apple Clang 21, Bun 1.4.5, Bend 2.0.41, Python 3.9.6, supplied Krait 0.1.2 release binary SHA-256 `76efe6e58fb30e9c7d60a30f3a50f621517143c869dac62fad5e5b71d80d31eb`. The tested pixels.kr SHA-256 was `ea9e8701b369808d923557730a8cb061279a663214529de72b37146dc5d549dc`. The binary was built from c48d6ba and the compute changes committed together with this document.

## Results and limits

Three consecutive batches each shuffled sizes and randomized executable order over 30 pairs per size. Each row pools 90 pairs. Bend used `+RTS --threads 1 --gpu off` and Krait used `--backend serial`.

| Pixels | Bend p50 / p95 ms | Krait p50 / p95 ms | Median paired Bend − Krait ms |
|---:|---:|---:|---:|
| 257 | 2.232 / 2.487 | 2.042 / 2.302 | 0.191 |
| 65,539 | 3.638 / 3.955 | 2.218 / 2.581 | 1.411 |
| 1,048,576 | 24.316 / 25.103 | 3.707 / 4.012 | 20.597 |

Wall time includes process startup, reading, conversion, mapping, writing and exit. Bend opens named files through Base. Python opens equivalent regular files for Krait stdin and stdout inside the timer. Compilation, fixture creation, previous-output removal and verification are excluded. File caches can be warm. No durable-write flush is requested.

These consecutive batches share one machine and build. They do not establish independent-session uncertainty, steady-state in-process throughput, memory use, energy, thermal stability or GPU performance. A placement decision under the [adoption plan](BEND_ADOPTION_PLAN.md) still needs equivalent resident buffers, separate kernel measurements and the broader hardware and worker sweep.
