#!/usr/bin/env bash
# csv with a text for each field: which flags matter on x86-64, and a profile.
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
cd /tmp/w; names="rust=/tmp/w/rust/target/release/r"
python3 - <<'P'
import re
for p in ("csv_fields", "csv_filter"):
    s = open(p + ".c").read()
    t, n = re.subn(r'if \(!krait_in\(i, v->v_len\) \|\| !krait_in\(i, v->v_buf\.len\)\) krait_outside\((".*?"), i, .*?, fn, line\);', r'int64_t n = v->v_len < v->v_buf.len ? v->v_len : v->v_buf.len;\n    if (!krait_in(i, n)) krait_outside(\1, i, n, fn, line);', s)
    assert n
    open(p + "_min.c", "w").write(t)
P
while read -r name file flags; do
    gcc -std=c11 -w -O2 -fstack-protector $flags -o $file-$name $file.c -pthread -lm
    echo "$name: $file $flags"; names="$names $name=/tmp/w/$file-$name"
done <<'E'
two csv_fields
min csv_fields_min
twonoslp csv_fields -fno-tree-slp-vectorize
minnoslp csv_fields_min -fno-tree-slp-vectorize
twoo3 csv_fields -O3
filtertwo csv_filter
filtermin csv_filter_min
filterminnoslp csv_filter_min -fno-tree-slp-vectorize
E
python3 $GITHUB_WORKSPACE/.github/mem.py --runs 21 $names -- /tmp/w/data.csv
sudo apt-get install -y -qq linux-tools-$(uname -r) > /dev/null 2>&1 || sudo apt-get install -y -qq linux-tools-azure > /dev/null 2>&1 || true
P=$(ls /usr/lib/linux-tools*/perf /usr/lib/linux-*tools*/perf 2>/dev/null | head -1); P=${P:-perf}
echo -1 | sudo tee /proc/sys/kernel/perf_event_paranoid > /dev/null
gcc -std=c11 -w -O2 -g -fstack-protector -fno-tree-slp-vectorize -o prof csv_fields_min.c -pthread -lm
$P record -q -F 10000 -e cpu-clock -o p.data sh -c 'for i in 1 2 3 4 5 6 7 8 9 10; do ./prof data.csv > /dev/null; done' 2>&1 | tail -2
$P report -i p.data --stdio --percent-limit 0.7 --sort symbol 2>/dev/null | grep -v '^#' | grep -v '^$' | head -26 | cut -c1-110
for f in krait_f_main krait_f_std_3a__3a_vec_3a__3a_Vec_3c_String_3e__3a__3a_push.isra.0 krait_f_csv_3a__3a_put_5f_fields.constprop.0.isra.0 krait_string_from krait_positions; do echo "== $f"; $P annotate -i p.data --stdio --no-source -s $f 2>/dev/null > ann; awk '$1+0 >= 3.5 {print NR}' ann | while read n; do sed -n "$((n-2)),$((n))p" ann | cut -c1-110; echo; done | head -44; done
