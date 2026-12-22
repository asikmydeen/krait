#!/usr/bin/env bash
# Leak check: builds every tests/pass program with the C backend and runs it
# under macOS `leaks --atExit`, requiring 0 leaked bytes.
set -uo pipefail
cd "$(dirname "$0")/.."

BIN=./target/release/krait
if [ ! -x "$BIN" ]; then
    echo "error: $BIN not found; run: cargo build --release" >&2
    exit 1
fi
if ! command -v leaks >/dev/null 2>&1; then
    echo 'skip: macOS leaks tool not available'
    exit 0
fi

fail=0
total=0
for f in tests/pass/*.kr; do
    n=$(basename "$f" .kr)
    total=$((total + 1))
    if ! "$BIN" build "$f" -o "/tmp/krait_leak_$n" >/dev/null 2>&1; then
        echo "FAIL (build): $f"
        fail=$((fail + 1))
        continue
    fi
    res=$(leaks --atExit -- "/tmp/krait_leak_$n" 2>&1 | grep -oE "[0-9]+ leaks? for [0-9]+ total leaked bytes" | head -1)
    if [ "$res" != "0 leaks for 0 total leaked bytes" ]; then
        echo "FAIL (leak): $f => ${res:-no summary}"
        fail=$((fail + 1))
    fi
done
echo "$((total - fail))/$total programs leak-free"
[ "$fail" -eq 0 ]
