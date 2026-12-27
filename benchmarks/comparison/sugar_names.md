# Sharing function names during desugaring

The comparison uses the same compiler sources and build profile for both binaries. Only `src/sugar.rs` changes. The baseline copies every function name into a fresh set before walking each function. The change shares the immutable set of function names and keeps parameters, bindings and generated names in a per-function set. Builtin rewrites still consult both sets.

Build from the port checkout with its `check --timings` implementation present. This stages the current sources in a temporary directory and takes the exact pre-change version of `src/sugar.rs` from the base commit:

```sh
scratch=$(mktemp -d)
git ls-files -co --exclude-standard -z | tar -c -f "$scratch/current.tar" --null -T -
mkdir "$scratch/before"
tar -xf "$scratch/current.tar" -C "$scratch/before"
git show 371b588e4f4ab4f0a186cfc53e4546f70b196cf8:src/sugar.rs > "$scratch/before/src/sugar.rs"
CARGO_TARGET_DIR="$scratch/target-before" cargo build --release --locked --manifest-path "$scratch/before/Cargo.toml"
CARGO_TARGET_DIR="$scratch/target-after" cargo build --release --locked
python3 -B benchmarks/comparison/sugar_names.py --rounds 12 \
    --before "$scratch/target-before/release/krait" --after "$scratch/target-after/release/krait"
```

The generated fixture contains 32 modules, 64 leaf functions per module, 32 group functions, a separate function and `main`. The second input is the service-injection example with its trait, real clock and test provider. The driver performs one warm-up per binary and input, then alternates process order for 12 pairs. Each measured process has a fresh cache directory. The operating-system file cache stays warm. Elapsed time includes process launch and exit. Internal timings come from the compiler's own stage report.

| Median milliseconds, Apple M5 Pro, macOS 27.3 arm64 | Before | After |
|---|---:|---:|
| Generated graph, desugaring and monomorphization | 101.208 | 2.003 |
| Generated graph, total check process | 135.720 | 37.919 |
| Service-injection example, desugaring and monomorphization | 0.207 | 0.204 |
| Service-injection example, total check process | 35.557 | 35.310 |

The generated concrete-function graph accounts for the large difference. Each real-project measurement uses the same two source files. The sub-millisecond difference in its process medians is small relative to process startup variation. [Raw stage and process samples](sugar_names_results.json)
