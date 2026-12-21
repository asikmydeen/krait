#!/usr/bin/env bash
# Krait test suite.
#   tests/pass/*.kr          must run and match the .out file next to it
#   tests/fail/*.kr          must be rejected by the compiler (exit 1)
#   tests/runtime_fail/*.kr  must compile but fail at runtime (exit 2)
set -uo pipefail
cd "$(dirname "$0")/.."

BIN=./target/release/krait
if [ ! -x "$BIN" ]; then
    echo "error: $BIN not found; run: cargo build --release" >&2
    exit 1
fi

fail=0
total=0

for f in tests/pass/*.kr; do
    total=$((total + 1))
    expected="${f%.kr}.out"
    actual=$("$BIN" run "$f" 2>&1)
    if [ "$actual" != "$(cat "$expected")" ]; then
        echo "FAIL (wrong output): $f"
        diff <(printf '%s\n' "$actual") "$expected" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
done

for f in tests/fail/*.kr; do
    total=$((total + 1))
    if "$BIN" run "$f" >/dev/null 2>&1; then
        echo "FAIL (compiled but should not): $f"
        fail=$((fail + 1))
    fi
done

for f in tests/runtime_fail/*.kr; do
    total=$((total + 1))
    "$BIN" run "$f" >/dev/null 2>&1
    code=$?
    if [ "$code" -ne 2 ]; then
        echo "FAIL (expected runtime failure, exit 2, got $code): $f"
        fail=$((fail + 1))
    fi
done

echo "$((total - fail))/$total tests passed"
[ "$fail" -eq 0 ]
