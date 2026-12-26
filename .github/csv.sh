#!/usr/bin/env bash
# csv with a text for each field: what flags of GCC change on x86-64.
set -e
lscpu | grep "Model name"; gcc --version | head -1
cd $GITHUB_WORKSPACE; cargo build --release --locked 2>&1 | tail -1
mkdir -p /tmp/w/new-src /tmp/w/rust/src; cp benchmarks/packages/csv_*.kr /tmp/w/new-src/
printf '[dependencies]\ncsv = "%s"\n' "$GITHUB_WORKSPACE/csvnew" > /tmp/w/new-src/krait.toml
cp benchmarks/packages/csv_filter.rs /tmp/w/rust/src/main.rs
printf '[package]\nname = "r"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\ncsv = "1"\n' > /tmp/w/rust/Cargo.toml
(cd /tmp/w/rust && cargo build --release 2>&1 | tail -1)
python3 - <<'P'
import importlib.util, pathlib
s = importlib.util.spec_from_file_location("bench", "benchmarks/packages/bench.py"); m = importlib.util.module_from_spec(s); s.loader.exec_module(m)
m.rows(pathlib.Path("/tmp/w/data.csv"), 1_000_000)
P
for p in csv_fields csv_filter; do target/release/krait build /tmp/w/new-src/$p.kr -o /tmp/w/$p --emit-c /tmp/w/$p.c; done
cd /tmp/w; names="rust=/tmp/w/rust/target/release/r"; i=0
while read -r name flags; do
    for p in csv_fields csv_filter; do ${CC:-gcc} -std=c11 -w -O2 -fstack-protector $flags -o $p-$name $p.c -pthread -lm; done
    echo "$name: $flags"; names="$names $name=/tmp/w/csv_fields-$name"
done <<'E'
base
noslp -fno-tree-slp-vectorize
novec -fno-tree-vectorize
gpr -fno-tree-slp-vectorize -mtune-ctrl=^sse_unaligned_load_optimal,^sse_unaligned_store_optimal
gpronly -mtune-ctrl=^sse_unaligned_load_optimal,^sse_unaligned_store_optimal
o3 -O3
o3gpr -O3 -fno-tree-slp-vectorize -mtune-ctrl=^sse_unaligned_load_optimal,^sse_unaligned_store_optimal
forward -favoid-store-forwarding
inline -finline-limit=300
nocf -fcf-protection=none -fno-stack-clash-protection -U_FORTIFY_SOURCE
E
clang -std=c11 -w -O2 -o csv_fields-clang csv_fields.c -pthread -lm && names="$names clang=/tmp/w/csv_fields-clang"
python3 $GITHUB_WORKSPACE/.github/mem.py --runs 21 $names filter=/tmp/w/csv_filter-base filtergpr=/tmp/w/csv_filter-gpr -- /tmp/w/data.csv
