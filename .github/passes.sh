#!/usr/bin/env bash
# Which part of -O3 helps, on AMD and on Intel.
set -e
lscpu | grep "Model name"
cd $GITHUB_WORKSPACE; cargo build --release --locked 2>&1 | tail -1
mkdir -p /tmp/w/new-src /tmp/w/rust/src
cp benchmarks/packages/csv_*.kr /tmp/w/new-src/
printf '[dependencies]\ncsv = "%s"\n' "$GITHUB_WORKSPACE/csvnew" > /tmp/w/new-src/krait.toml
cp benchmarks/packages/csv_filter.rs /tmp/w/rust/src/main.rs
printf '[package]\nname = "r"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\ncsv = "1"\n' > /tmp/w/rust/Cargo.toml
(cd /tmp/w/rust && cargo build --release 2>&1 | tail -1)
python3 .github/shapes.py /tmp/w 300000
python3 - <<'P'
import importlib.util, pathlib
s = importlib.util.spec_from_file_location("bench", "benchmarks/packages/bench.py"); m = importlib.util.module_from_spec(s); s.loader.exec_module(m)
m.rows(pathlib.Path("/tmp/w/data.csv"), 1_000_000)
P
target/release/krait build /tmp/w/new-src/csv_fields.kr -o /tmp/w/csv_fields --emit-c /tmp/w/now.c
python3 .github/unroll.py /tmp/w/now.c /tmp/w/unroll.c
cd /tmp/w; names=""
while read -r name file flags; do
    gcc -std=c11 -w -O2 -fstack-protector $flags -o f-$name $file.c -pthread -lm; names="$names $name=/tmp/w/f-$name"
done < $GITHUB_WORKSPACE/.github/flags
for s in short quoted data; do echo "== $s"; python3 $GITHUB_WORKSPACE/.github/mem.py --runs 21 rust=/tmp/w/rust/target/release/r $names -- /tmp/w/$s.csv; done
