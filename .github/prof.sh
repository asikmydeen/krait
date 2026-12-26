#!/usr/bin/env bash
# Where the time goes for short and for quoted fields, on AMD.
set -e
lscpu | grep "Model name"; lscpu | grep -q AMD || exit 0
cd $GITHUB_WORKSPACE; cargo build --release --locked 2>&1 | tail -1
mkdir -p /tmp/w/new-src /tmp/w/rust/src
cp benchmarks/packages/csv_*.kr /tmp/w/new-src/
printf '[dependencies]\ncsv = "%s"\n' "$GITHUB_WORKSPACE/csvnew" > /tmp/w/new-src/krait.toml
cp benchmarks/packages/csv_filter.rs /tmp/w/rust/src/main.rs
printf '[package]\nname = "r"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\ncsv = "1"\n' > /tmp/w/rust/Cargo.toml
(cd /tmp/w/rust && cargo build --release 2>&1 | tail -1)
python3 .github/shapes.py /tmp/w 1000000
target/release/krait build /tmp/w/new-src/csv_fields.kr -o /tmp/w/csv_fields --emit-c /tmp/w/csv_fields.c
cd /tmp/w
for v in $(cat $GITHUB_WORKSPACE/.github/flags | cut -d: -f1); do
    gcc -std=c11 -w -O2 -fstack-protector $(grep "^$v:" $GITHUB_WORKSPACE/.github/flags | cut -d: -f2-) -o f-$v csv_fields.c -pthread -lm
done
for s in short quoted; do
    echo "== $s"
    python3 $GITHUB_WORKSPACE/.github/mem.py --runs 15 rust=/tmp/w/rust/target/release/r $(for v in $(cut -d: -f1 $GITHUB_WORKSPACE/.github/flags); do echo "$v=/tmp/w/f-$v"; done) -- /tmp/w/$s.csv
done
sudo apt-get install -y -qq linux-tools-$(uname -r) > /dev/null 2>&1 || sudo apt-get install -y -qq linux-tools-azure > /dev/null 2>&1 || true
P=$(ls /usr/lib/linux-tools*/perf /usr/lib/linux-*tools*/perf 2>/dev/null | head -1); P=${P:-perf}
echo -1 | sudo tee /proc/sys/kernel/perf_event_paranoid > /dev/null
$P stat -e cycles,instructions,branch-misses ./f-now short.csv 2>&1 > /dev/null | head -12
for s in short quoted; do
    $P record -q -F 10000 -e cpu-clock -o p.data sh -c "for i in 1 2 3 4 5 6 7 8 9 10; do ./f-now $s.csv > /dev/null; done" 2>&1 | tail -2
    echo "== profile $s"; $P report -i p.data --stdio --percent-limit 0.7 --sort symbol 2>/dev/null | grep -v '^#' | grep -v '^$' | head -26 | cut -c1-110
    for f in $($P report -i p.data --stdio --percent-limit 3 --sort symbol 2>/dev/null | grep -v '^#' | grep '\[\.\]' | awk '{print $3}'); do echo "-- $s $f"; $P annotate -i p.data --stdio --no-source -s $f 2>/dev/null > ann; awk '$1+0 >= 2.0 {print NR}' ann | while read n; do sed -n "$((n-3)),$((n))p" ann | cut -c1-100; echo; done | head -90; done
done
