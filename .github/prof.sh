#!/usr/bin/env bash
# Where the time goes for short and for quoted fields, on AMD.
set -e
lscpu | grep "Model name"; lscpu | grep -q "EPYC 7763\|EPYC 9V74" || exit 0
gcc -Q --help=target | grep -m1 -- "-march="
cd $GITHUB_WORKSPACE; cargo build --release --locked 2>&1 | tail -1
mkdir -p /tmp/w/new-src /tmp/w/rust/src
cp benchmarks/packages/csv_*.kr /tmp/w/new-src/
printf '[dependencies]\ncsv = "%s"\n' "$GITHUB_WORKSPACE/csvnew" > /tmp/w/new-src/krait.toml
cp benchmarks/packages/csv_filter.rs /tmp/w/rust/src/main.rs
printf '[package]\nname = "r"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\ncsv = "1"\n' > /tmp/w/rust/Cargo.toml
(cd /tmp/w/rust && cargo build --release 2>&1 | tail -1)
python3 .github/shapes.py /tmp/w 1000000
target/release/krait build /tmp/w/new-src/csv_fields.kr -o /tmp/w/csv_fields --emit-c /tmp/w/now.c
python3 .github/two.py /tmp/w/now.c /tmp/w/two.c
cd /tmp/w; names=""
while read -r name file flags; do
    gcc -std=c11 -w -O2 -fstack-protector $flags -o f-$name $file.c -pthread -lm; names="$names $name=/tmp/w/f-$name"
done < $GITHUB_WORKSPACE/.github/flags
for s in short quoted; do echo "== $s"; python3 $GITHUB_WORKSPACE/.github/mem.py --runs 15 rust=/tmp/w/rust/target/release/r $names -- /tmp/w/$s.csv; done
sudo apt-get install -y -qq linux-tools-$(uname -r) > /dev/null 2>&1 || sudo apt-get install -y -qq linux-tools-azure > /dev/null 2>&1 || true
P=$(ls /usr/lib/linux-tools*/perf /usr/lib/linux-*tools*/perf 2>/dev/null | head -1); P=${P:-perf}
echo -1 | sudo tee /proc/sys/kernel/perf_event_paranoid > /dev/null
b=f-$(cat $GITHUB_WORKSPACE/.github/profiled)
for s in short quoted; do
    $P record -q -F 10000 -e cpu-clock -o p.data sh -c "for i in 1 2 3 4 5 6 7 8 9 10; do ./$b $s.csv > /dev/null; done" 2>&1 | tail -2
    echo "== profile $s"; $P report -i p.data --stdio --percent-limit 0.7 --sort symbol 2>/dev/null | grep -v '^#' | grep -v '^$' | head -26 | cut -c1-110
    for f in $($P report -i p.data --stdio --percent-limit 2.5 --sort symbol 2>/dev/null | grep -v '^#' | grep '\[\.\]' | awk '{print $3}'); do echo "-- $s $f"; $P annotate -i p.data --stdio --no-source -s $f 2>/dev/null > ann; awk '$1+0 >= 2.5 {print NR}' ann | while read n; do sed -n "$((n-3)),$((n))p" ann | cut -c1-100; echo; done | head -90; done
done
