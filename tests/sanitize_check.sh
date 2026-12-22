#!/usr/bin/env bash
# Sanitizer check: builds every tests/pass program with the C backend under
# AddressSanitizer + UndefinedBehaviorSanitizer, runs it, and requires the
# output to match the expected file with no sanitizer finding.
set -uo pipefail
cd "$(dirname "$0")/.."

BIN=./target/release/krait
if [ ! -x "$BIN" ]; then
    echo "error: $BIN not found; run: cargo build --release" >&2
    exit 1
fi
if ! printf 'int main(void) { return 0; }\n' | ${CC:-cc} -fsanitize=address,undefined -x c - -o /dev/null >/dev/null 2>&1; then
    echo "skip: C compiler does not support -fsanitize=address,undefined"
    exit 0
fi

SAN_FLAGS="-fsanitize=address,undefined -fno-omit-frame-pointer -g"
OUT_DIR=$(mktemp -d)
trap 'rm -rf "$OUT_DIR"' EXIT

fail=0
total=0
for f in tests/pass/*.kr; do
    n=$(basename "$f" .kr)
    # heap_free.kr asserts the RSS stays under a limit; sanitizer shadow
    # memory and redzones make that threshold meaningless.
    if [ "$n" = "heap_free" ]; then
        continue
    fi
    total=$((total + 1))
    if ! "$BIN" build "$f" -o "$OUT_DIR/$n" --cc-flags "$SAN_FLAGS" >"$OUT_DIR/$n.build.log" 2>&1; then
        echo "FAIL (build): $f"
        fail=$((fail + 1))
        continue
    fi
    out=$(ASAN_OPTIONS=detect_leaks=0 "$OUT_DIR/$n" 2>&1)
    code=$?
    if [ "$code" -ne 0 ] || [ "$out" != "$(cat "${f%.kr}.out")" ]; then
        echo "FAIL (sanitizer): $f (exit $code)"
        printf '%s\n' "$out" | head -20 | sed 's/^/    /'
        fail=$((fail + 1))
    fi
done
echo "$((total - fail))/$total programs clean under ASan+UBSan"
[ "$fail" -eq 0 ]
