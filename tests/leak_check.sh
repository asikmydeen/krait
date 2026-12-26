#!/usr/bin/env bash
# Leak check: builds every tests/pass program with the C backend and runs it
# under macOS `leaks --atExit`, requiring 0 leaked bytes. The same for the
# programs of tests/native with tasks, handles of C, Python and Rust. What an error
# in an `attempt` stops stays in memory, so those programs are left out.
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

. tests/languages.sh
fail=0
total=0
for f in tests/pass/*.kr tests/native/task_*.kr tests/native/extern_*.kr tests/native/python_*.kr tests/native/rust_*.kr; do
    n=$(basename "$f" .kr)
    case "$n" in *javascript*) continue ;; esac
    has_languages "$n" || continue
    grep -q 'attempt(' "$f" && continue
    total=$((total + 1))
    # `leaks` only sees what `malloc` gives, and what `main` drops before the program ends.
    if ! "$BIN" build "$f" -o "/tmp/krait_leak_$n" --cc-flags "$(cc_flags_of "$f")-DKRAIT_CHECK_MEMORY" >/dev/null 2>&1; then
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
# A library whose calls fail while Python still has what they lent to it.
if [ "$PYTHON_OK" -eq 1 ]; then
    total=$((total + 1))
    dir=$(mktemp -d)
    res=$("$BIN" build tests/library/guest.kr --lib --emit-c "$dir/guest.c" -o "$dir/guest.lib" >/dev/null 2>&1 &&
        cc -w -I "$(dirname "$(find "$dir" -name guest.h | head -1)")" "$dir/guest.c" tests/library/guest_host.c -o "$dir/host" -lpthread -lm &&
        leaks --atExit -- "$dir/host" 2>&1 | grep -oE "[0-9]+ leaks? for [0-9]+ total leaked bytes" | head -1)
    if [ "$res" != "0 leaks for 0 total leaked bytes" ]; then
        echo "FAIL (leak): tests/library/guest.kr => ${res:-no summary}"
        fail=$((fail + 1))
    fi
    rm -rf "$dir"
fi
echo "$((total - fail))/$total programs leak-free"
[ "$fail" -eq 0 ]
