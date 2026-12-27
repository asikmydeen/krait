# Rechecking a single edit with Krait

This experiment measures the syntax cache independently of file-change detection. Both builds
use the same content watcher, compiler options and release source tree. The control calls the
ordinary parser for every file. The treatment can reuse the raw syntax of unchanged files.
The ordinary checker runs after parsing in both builds.

The driver creates two identical 2,082-function projects from `blood_check.py`. Each process
checks its project once, then checks 16 alternating changes to one independent helper. It
checks the JSON success record and takes the duration from the watcher's completed-check
message. These durations start when the checker receives a change, after the edit-detection
poll. Within each pair the processes check their respective edits sequentially. The first
process alternates across pairs and rounds. New processes start with empty caches each round.

## Reproduce

The original measurements used the parse-only cache in the Blood port. Recreate that source
from its recorded revision. The source copies differ at one call in `src/loader.rs`.
An uncached build can warn that the cache entry fields and lookup function are unused.

```sh
work=$(mktemp -d)
for config in uncached cached; do
    mkdir "$work/$config"
    git archive daa2fa7ef584a7b4ab0384cc4293fe4926e0db70 | tar -x -C "$work/$config"
done
python3 - "$work/uncached/src/loader.rs" <<'PY'
from pathlib import Path
import sys
loader = Path(sys.argv[1])
src = loader.read_text()
lookup = "crate::watch::parse(&file_str, &canonical, src, id)"
assert src.count(lookup) == 1
loader.write_text(src.replace(lookup, "parse_file(&file_str, &src, id)"))
PY
for config in uncached cached; do
    (cd "$work/$config" && cargo build --release --locked)
done
python3 -B benchmarks/comparison/blood_watch.py --rounds 8 \
    --uncached "$work/uncached/target/release/krait" \
    --cached "$work/cached/target/release/krait"
```

## Results

Both builds include the optimized name lookup in `sugar.rs`. Over 128 pairs (eight
rounds of 16 edits), the median check took 25.865 ms without the syntax cache and
22.395 ms with it, a 13.4% reduction. The cached build finished first in 123 pairs.
The median within-pair saving was 3.225 ms. Populating the cache increased the first-check
median from 33.740 to 34.825 ms (eight starts per build). These timings describe one
project and one kind of edit.

The recorded binaries were built on an Apple M5 Pro running macOS 27.3 with rustc 1.98.1
(`48a229cea`). Both came from the same working tree based on Krait
`371b588e4f4ab4f0a186cfc53e4546f70b196cf8`. The SHA-256 identifiers of the executables,
individual timings and medians are in [the results](blood_watch_results.json).
Language and compute tests ran on the same machine. Its one-minute load average went
from 34.01 at the start of the paired run to 26.03 at the end, on 18 logical CPUs.

## Reusing name resolution

A second experiment on the merged Krait 0.2.3 compiler isolates the cost of resolving
unchanged modules. Both builds retain the parsed program and its prepared foreign bodies.
One build also retains successfully qualified syntax when the module graph, declaration
names, imports, traits and generic defaults still match. Both builds run type checking and
proof search for the whole program on every edit.

On the same 2,082-function fixture, the median body edit took 40.105 ms with only the
prepared syntax cache and 39.000 ms with qualification reuse. The latter finished first
in 84 of 128 paired edits. The median within-pair saving was 1.185 ms. The first check
took 60.090 and 59.720 ms respectively over eight starts per build. The one-minute load
average ranged from 40.47 at the start to 35.76 at the end on the 18-core Apple M5 Pro
running macOS 27.3, with rustc 1.98.1. This workload changes one independent function body.
Changes to names or defaults invalidate all qualified syntax for the next check. The raw
samples include outliers over 100 ms. [Machine, binary identities and samples](watch_resolution_results.json)

Keeping the second tree costs memory. On the same generated project, eight alternating
single-check processes per build had median peak resident sizes of 31.46 MiB in the control
and 36.20 MiB with qualification reuse. These measurements used macOS
`/usr/bin/time -l BINARY check main.kr --watch --max-checks 1 --json` from the fixture
directory and record the peak for the first check only.

To repeat the comparison from the merged tree, build two identical source copies and
disable name-resolution reuse in the control.

```sh
work=$(mktemp -d)
for config in uncached cached; do
    mkdir "$work/$config"
    cp -R Cargo.toml Cargo.lock src docs runtime std skills "$work/$config/"
done
python3 - "$work/uncached/src/loader.rs" <<'PY'
from pathlib import Path
import sys
loader = Path(sys.argv[1])
src = loader.read_text()
lookup = "let reuse = crate::watch::resolve_with(&modules, &defaults);"
assert src.count(lookup) == 1
loader.write_text(src.replace(lookup, "let reuse = false;"))
PY
for config in uncached cached; do
    (cd "$work/$config" && cargo build --release --locked)
done
python3 -B benchmarks/comparison/blood_watch.py --rounds 8 --edits 16 \
    --uncached "$work/uncached/target/release/krait" \
    --cached "$work/cached/target/release/krait"
```
