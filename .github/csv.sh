#!/usr/bin/env bash
# csv with a text for each field against Rust and against 0.2.2, for several shapes of data.
set -e
lscpu | grep "Model name"; gcc --version | head -1
cd $GITHUB_WORKSPACE; cargo build --release --locked 2>&1 | tail -1
mkdir -p /tmp/w/new-src /tmp/w/old-src /tmp/w/rust/src /tmp/w/krait022
cp benchmarks/packages/csv_*.kr /tmp/w/new-src/; cp benchmarks/packages/csv_*.kr /tmp/w/old-src/
printf '[dependencies]\ncsv = "%s"\n' "$GITHUB_WORKSPACE/csvnew" > /tmp/w/new-src/krait.toml
printf '[dependencies]\ncsv = "%s"\n' "$GITHUB_WORKSPACE/registry/csv/0.1.3" > /tmp/w/old-src/krait.toml
cp benchmarks/packages/csv_filter.rs /tmp/w/rust/src/main.rs
printf '[package]\nname = "r"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\ncsv = "1"\n' > /tmp/w/rust/Cargo.toml
(cd /tmp/w/rust && cargo build --release 2>&1 | tail -1)
python3 - <<'P'
import importlib.util, pathlib
s = importlib.util.spec_from_file_location("bench", "benchmarks/packages/bench.py"); m = importlib.util.module_from_spec(s); s.loader.exec_module(m)
m.rows(pathlib.Path("/tmp/w/data.csv"), 1_000_000)
P
python3 .github/shapes.py /tmp/w 300000
gh release download v0.2.2 -R asikmydeen/krait -D /tmp/w/krait022 -p 'krait-linux-x86_64.tar.gz' && ls /tmp/w/krait022 && (cd /tmp/w/krait022 && tar xf *.tar.gz)
old=$(find /tmp/w/krait022 -type f -name krait | head -1); $old --version
for p in csv_fields csv_filter; do
    target/release/krait build /tmp/w/new-src/$p.kr -o /tmp/w/$p
    $old build /tmp/w/old-src/$p.kr -o /tmp/w/$p-old
done
cd /tmp/w
for s in data short long quoted wide few; do
    rust/target/release/r $s.csv > want; ./csv_fields $s.csv | cmp - want && ./csv_fields-old $s.csv | cmp - want && echo "== $s: same output"
    python3 $GITHUB_WORKSPACE/.github/mem.py --runs 15 rust=/tmp/w/rust/target/release/r old=/tmp/w/csv_fields-old now=/tmp/w/csv_fields filterold=/tmp/w/csv_filter-old filternow=/tmp/w/csv_filter -- /tmp/w/$s.csv
done
