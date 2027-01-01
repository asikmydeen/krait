#!/usr/bin/env bash
# Leak check: builds every tests/pass program with the C backend and runs it
# under macOS `leaks --atExit`, requiring 0 leaked bytes. The same for the
# programs of tests/native with tasks, handles of C, Python and Rust.
set -uo pipefail
cd "$(dirname "$0")/.."

BIN=./target/release/saanru
if [ ! -x "$BIN" ]; then
    echo "error: $BIN not found; run: cargo build --release" >&2
    exit 1
fi
if ! command -v leaks >/dev/null 2>&1; then
    echo 'skip: macOS leaks tool not available'
    exit 0
fi

. tests/languages.sh
fail=0
total=0
for f in tests/pass/*.snru tests/native/task_*.snru tests/native/port_*.snru tests/native/extern_*.snru tests/native/python_*.snru tests/native/rust_*.snru; do
    n=$(basename "$f" .snru)
    case "$n" in *javascript*) continue ;; esac
    has_languages "$n" || continue
    total=$((total + 1))
    # `leaks` only sees what `malloc` gives, and what `main` drops before the program ends.
    if ! "$BIN" build "$f" -o "/tmp/saanru_leak_$n" --cc-flags "$(cc_flags_of "$f")-DSAANRU_CHECK_MEMORY" >/dev/null 2>&1; then
        echo "FAIL (build): $f"
        fail=$((fail + 1))
        continue
    fi
    res=$(leaks --atExit -- "/tmp/saanru_leak_$n" 2>&1 | grep -aoE "[0-9]+ leaks? for [0-9]+ total leaked bytes" | head -1)
    if [ "$res" != "0 leaks for 0 total leaked bytes" ]; then
        echo "FAIL (leak): $f => ${res:-no summary}"
        fail=$((fail + 1))
    fi
done
# A library whose calls fail while Python still has what they lent to it.
if [ "$PYTHON_OK" -eq 1 ]; then
    total=$((total + 1))
    dir=$(mktemp -d)
    "$BIN" build tests/library/guest.snru --lib --emit-c "$dir/guest.c" -o "$dir/guest.lib" >"$dir/log" 2>&1 &&
        cc -w -I "$(dirname "$(find "$dir" -name guest.h | head -1)")" "$dir/guest.c" tests/library/guest_host.c -o "$dir/host" -lpthread -lm >"$dir/log" 2>&1 &&
        leaks --atExit -- "$dir/host" >"$dir/log" 2>&1
    res=$(grep -aoE "[0-9]+ leaks? for [0-9]+ total leaked bytes" "$dir/log" | head -1)
    if [ "$res" != "0 leaks for 0 total leaked bytes" ]; then
        echo "FAIL (leak): tests/library/guest.snru => ${res:-no summary}"
        tail -5 "$dir/log" | sed 's/^/    | /'
        fail=$((fail + 1))
    fi
    rm -rf "$dir"
fi
echo "$((total - fail))/$total programs leak-free"
[ "$fail" -eq 0 ]
