#!/usr/bin/env bash
# Compiles the C generated on this machine inside a Linux container and checks
# that the programs produce the same output as the interpreter.
set -uo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
BIN="$ROOT/target/release/saanru"
IMAGE=saanru-linux-gcc

if ! command -v docker >/dev/null 2>&1; then
    echo "skip: docker not available"
    exit 0
fi
if ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
    if ! docker build -q -t "$IMAGE" tests/docker >/dev/null; then
        echo "FAIL (docker build)"
        exit 1
    fi
fi

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
total=0
fail=0
printf 'fn main() {\n    println(42);\n}\n' > "$WORK/empty.snru"

for f in tests/pass/*.snru; do
    [ -e "$f" ] || continue
    name=$(basename "$f" .snru)
    total=$((total + 1))
    "$BIN" build "$f" --emit-c "$WORK/$name.c" -o "$WORK/$name.host" >/dev/null 2>&1
    "$BIN" run --interp "$f" > "$WORK/$name.expected" 2>/dev/null
done
# Native-only tests are compared against their recorded output.
for f in tests/native/*.snru; do
    [ -e "$f" ] || continue
    if grep -q '^// host-only' "$f"; then
        continue
    fi
    name=$(basename "$f" .snru)
    # Those with other languages need more than a C compiler; CI runs them on Linux.
    case "$name" in *python*|*javascript*|rust*) continue ;; esac
    total=$((total + 1))
    "$BIN" build "$f" --emit-c "$WORK/$name.c" -o "$WORK/$name.host" >/dev/null 2>&1
    cp "${f%.snru}.out" "$WORK/$name.expected"
done

# Compile and run everything inside one Linux container. The repo is mounted
# read-only at /src so tests that read relative paths still find their inputs.
docker run --rm -v "$WORK:/work" -v "$ROOT:/src:ro" -w /src "$IMAGE" sh -c '
    for f in /work/*.c; do
        name=$(basename "$f" .c)
        if ! gcc -std=c11 -O2 -o "/work/$name.bin" "$f" -lm -lpthread -lsqlite3 2> "/work/$name.cerr"; then
            echo "COMPILE_FAIL $name"
            head -3 "/work/$name.cerr"
            continue
        fi
        (cd /src && "/work/$name.bin") > "/work/$name.out" 2>/dev/null
        echo "RAN $name"
    done
' > "$WORK/log" 2>&1

for f in "$WORK"/*.c; do
    name=$(basename "$f" .c)
    if ! grep -q "^RAN $name$" "$WORK/log"; then
        echo "FAIL (Linux build) $name"
        grep "COMPILE_FAIL $name" -A 3 "$WORK/log" | sed 's/^/    /'
        fail=$((fail + 1))
        continue
    fi
    if ! diff -q "$WORK/$name.expected" "$WORK/$name.out" >/dev/null; then
        echo "FAIL (Linux output differs) $name"
        diff "$WORK/$name.expected" "$WORK/$name.out" | head -10 | sed 's/^/    /'
        fail=$((fail + 1))
    fi
done

echo "Linux check: $((total - fail))/$total programs matched"
[ "$fail" -eq 0 ]
