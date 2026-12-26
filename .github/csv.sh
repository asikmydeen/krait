#!/usr/bin/env bash
# csv with a text for each field: Krait 0.2.2, Krait now and Rust.
set -e
lscpu | grep "Model name"; gcc --version | head -1; rustc --version
mkdir -p /tmp/w; cd /tmp/w; gh release download v0.2.2 -R asikmydeen/krait -p 'krait-linux-x86_64.tar.gz' -O old.tar.gz; mkdir -p old; tar xzf old.tar.gz -C old; OLD=$(find old -name krait -type f | head -1); $OLD version
cd $GITHUB_WORKSPACE; cargo build --release --locked 2>&1 | tail -1
for v in old new; do
    mkdir -p /tmp/w/$v-src; cp benchmarks/packages/csv_*.kr /tmp/w/$v-src/
    printf '[dependencies]\ncsv = "%s"\n' "$GITHUB_WORKSPACE/$([ $v = old ] && echo registry/csv/0.1.3 || echo csvnew)" > /tmp/w/$v-src/krait.toml
done
for p in csv_fields csv_filter; do
    /tmp/w/$OLD build /tmp/w/old-src/$p.kr -o /tmp/w/old-$p; target/release/krait build /tmp/w/new-src/$p.kr -o /tmp/w/new-$p
    target/release/krait build /tmp/w/new-src/$p.kr -o /tmp/w/strong-$p --cc-flags -fstack-protector-strong
done
mkdir -p /tmp/w/rust/src; cp benchmarks/packages/csv_filter.rs /tmp/w/rust/src/main.rs
printf '[package]\nname = "r"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\ncsv = "1"\n' > /tmp/w/rust/Cargo.toml
(cd /tmp/w/rust && cargo build --release 2>&1 | tail -1)
python3 - <<'P'
import importlib.util, pathlib
s = importlib.util.spec_from_file_location("bench", "benchmarks/packages/bench.py"); m = importlib.util.module_from_spec(s); s.loader.exec_module(m)
m.rows(pathlib.Path("/tmp/w/data.csv"), 1_000_000)
P
R=/tmp/w/rust/target/release/r
for p in old-csv_fields new-csv_fields new-csv_filter; do /tmp/w/$p /tmp/w/data.csv | cmp - <($R /tmp/w/data.csv) && echo "$p: same output"; done
python3 .github/mem.py --runs 31 rust=$R fields022=/tmp/w/old-csv_fields fields=/tmp/w/new-csv_fields fields-strong=/tmp/w/strong-csv_fields filter022=/tmp/w/old-csv_filter filter=/tmp/w/new-csv_filter -- /tmp/w/data.csv
