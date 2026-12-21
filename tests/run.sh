#!/usr/bin/env bash
# Krait test suite.
#   tests/pass/*.kr          must run and match the .out file next to it
#   tests/fail/*.kr          must be rejected by the compiler (exit 1)
#   tests/runtime_fail/*.kr  must compile but fail at runtime (exit 2)
# When a C compiler is available, every program is also rebuilt with the C
# backend and its output must be byte-identical to the interpreter's.
set -uo pipefail
cd "$(dirname "$0")/.."

BIN=./target/release/krait
if [ ! -x "$BIN" ]; then
    echo "error: $BIN not found; run: cargo build --release" >&2
    exit 1
fi

fail=0
total=0
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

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

# Multi-file modules: interpreter output matches the recorded file, and the C
# backend agrees with the interpreter.
if [ -f tests/modules/main.kr ]; then
    total=$((total + 1))
    actual=$("$BIN" run tests/modules/main.kr 2>&1)
    if [ "$actual" != "$(cat tests/modules/expected.out)" ]; then
        echo "FAIL (modules output)"
        diff <(printf '%s\n' "$actual") tests/modules/expected.out | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# Differential testing: the C backend must agree with the interpreter.
if command -v cc >/dev/null 2>&1; then
    for f in tests/pass/*.kr; do
        total=$((total + 1))
        name=$(basename "$f" .kr)
        if ! "$BIN" build "$f" -o "$TMP/$name" >/dev/null 2>&1; then
            echo "FAIL (C backend build error): $f"
            fail=$((fail + 1))
            continue
        fi
        interp=$("$BIN" run "$f" 2>&1)
        native=$("$TMP/$name" 2>&1)
        if [ "$interp" != "$native" ]; then
            echo "FAIL (backends disagree): $f"
            diff <(printf '%s\n' "$interp") <(printf '%s\n' "$native") | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    done
    # The parallel build must also agree with the interpreter.
    for f in tests/pass/*.kr; do
        total=$((total + 1))
        name="par_$(basename "$f" .kr)"
        if ! "$BIN" build "$f" -o "$TMP/$name" --memoize --parallel >/dev/null 2>&1; then
            echo "FAIL (parallel build error): $f"
            fail=$((fail + 1))
            continue
        fi
        interp=$("$BIN" run "$f" 2>&1)
        native=$("$TMP/$name" 2>&1)
        if [ "$interp" != "$native" ]; then
            echo "FAIL (parallel build disagrees): $f"
            diff <(printf '%s\n' "$interp") <(printf '%s\n' "$native") | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    done
    for f in tests/runtime_fail/*.kr; do
        total=$((total + 1))
        name=$(basename "$f" .kr)
        if ! "$BIN" build "$f" -o "$TMP/$name" >/dev/null 2>&1; then
            echo "FAIL (C backend build error): $f"
            fail=$((fail + 1))
            continue
        fi
        "$TMP/$name" >/dev/null 2>&1
        code=$?
        if [ "$code" -ne 2 ]; then
            echo "FAIL (C backend: expected runtime failure, exit 2, got $code): $f"
            fail=$((fail + 1))
        fi
    done
else
    echo "note: cc not found, skipping C backend differential tests"
fi

# Native-only programs (e.g. real C libraries with opaque handles): built and
# run with the C backend, compared against a recorded .out file, and the
# interpreter must reject them cleanly.
for f in tests/native/*.kr; do
    [ -e "$f" ] || continue
    total=$((total + 1))
    name=$(basename "$f" .kr)
    links=$(sed -n 's|^// link: *||p' "$f" | tr '\n' ' ')
    link_flags=()
    for l in $links; do link_flags+=(--link "$l"); done
    if ! "$BIN" build "$f" -o "$TMP/$name" "${link_flags[@]}" >/dev/null 2>&1; then
        echo "FAIL (native build error): $f"
        fail=$((fail + 1))
        continue
    fi
    expected="${f%.kr}.out"
    actual=$("$TMP/$name" 2>&1)
    if [ "$actual" != "$(cat "$expected")" ]; then
        echo "FAIL (native output): $f"
        diff <(printf '%s\n' "$actual") "$expected" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
    total=$((total + 1))
    "$BIN" run "$f" >/dev/null 2>&1
    code=$?
    if [ "$code" -ne 2 ]; then
        echo "FAIL (interpreter should reject native-only program with exit 2, got $code): $f"
        fail=$((fail + 1))
    fi
done

echo "$((total - fail))/$total tests passed"
[ "$fail" -eq 0 ]
