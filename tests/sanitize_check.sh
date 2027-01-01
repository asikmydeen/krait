#!/usr/bin/env bash
# Sanitizer check: builds every tests/pass program with the C backend under
# AddressSanitizer + UndefinedBehaviorSanitizer, runs it, and requires the
# output to match the expected file with no sanitizer finding. The same for
# the programs of tests/native with tasks, handles of C, Python and Rust. Those with
# JavaScript run inside of `node`, which only Linux can load a sanitizer into.
set -uo pipefail
cd "$(dirname "$0")/.."

BIN=./target/release/saanru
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

. tests/languages.sh
fail=0
total=0
for f in tests/pass/*.snru tests/native/task_*.snru tests/native/port_*.snru tests/native/extern_*.snru tests/native/python_*.snru tests/native/rust_*.snru; do
    n=$(basename "$f" .snru)
    # heap_free*.snru assert that the RSS stays under a limit; sanitizer shadow
    # memory and redzones make that threshold meaningless.
    case "$n" in heap_free* | *javascript*) continue ;; esac
    has_languages "$n" || continue
    total=$((total + 1))
    if ! "$BIN" build "$f" -o "$OUT_DIR/$n" --cc-flags "$(cc_flags_of "$f")$SAN_FLAGS" >"$OUT_DIR/$n.build.log" 2>&1; then
        echo "FAIL (build): $f"
        fail=$((fail + 1))
        continue
    fi
    leak=0
    case "$n" in task_scope_errors|task_scope_async) [ "$(uname)" = Linux ] && leak=1 ;; esac
    out=$(ASAN_OPTIONS=detect_leaks=$leak "$OUT_DIR/$n" 2>&1)
    code=$?
    if [ "$code" -ne 0 ] || [ "$out" != "$(cat "${f%.snru}.out")" ]; then
        echo "FAIL (sanitizer): $f (exit $code)"
        printf '%s\n' "$out" | head -20 | sed 's/^/    /'
        fail=$((fail + 1))
    fi
done
if [ "$(uname)" = Linux ] && [ "$NODE_OK" -eq 1 ]; then
    asan=$(${CC:-cc} -print-file-name=libasan.so)
    for f in tests/native/*javascript*.snru; do
        n=$(basename "$f" .snru)
        has_languages "$n" || continue
        [ -f "$asan" ] || continue
        total=$((total + 1))
        # JavaScript goes on while a call of it waits, so a pointer into a stack that is gone is
        # the likely mistake. And Node.js must not have the handler for faults, or there is a
        # crash without a report.
        if ! "$BIN" build "$f" -o "$OUT_DIR/$n" --cc-flags "$(cc_flags_of "$f")-fsanitize=address -fno-omit-frame-pointer -g" >"$OUT_DIR/log" 2>&1 ||
            ! ASAN_OPTIONS=detect_leaks=0:detect_stack_use_after_return=1:handle_segv=2 LD_PRELOAD=$asan "$OUT_DIR/$n" >"$OUT_DIR/log" 2>&1 ||
            ! diff "$OUT_DIR/log" "${f%.snru}.out" >"$OUT_DIR/diff"; then
            echo "FAIL (sanitizer): $f"
            grep -A30 'ERROR: AddressSanitizer' "$OUT_DIR/log" | head -40 | sed 's/^/    /'
            tail -5 "$OUT_DIR/log" | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    done
fi
# Threads of the program next to tasks, and to those of C, Python and Rust.
for f in tests/pass/task_threads.snru tests/pass/task_port_threads.snru tests/native/port_c.snru tests/native/port_many.snru tests/native/python_threads.snru tests/native/rust_async.snru; do
    has_languages "$(basename "$f")" || continue
    total=$((total + 1))
    if ! "$BIN" build "$f" --parallel -o "$OUT_DIR/threads" --cc-flags "$(cc_flags_of "$f")-fsanitize=thread -g" >"$OUT_DIR/log" 2>&1 ||
        ! "$OUT_DIR/threads" >"$OUT_DIR/log" 2>&1 || ! diff "$OUT_DIR/log" "${f%.snru}.out" >/dev/null; then
        echo "FAIL (sanitizer thread): $f"
        head -20 "$OUT_DIR/log" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
done
# Libraries: calls that fail give their memory back, also while threads use it.
library_compiler="$PWD/$BIN"
for l in retain crew guest; do
    [ "$l" = guest ] && [ "$PYTHON_OK" -eq 0 ] && continue
    # Compile using the basename recorded in the expected diagnostics.
    if ! (cp "tests/library/$l.snru" "$OUT_DIR/$l.snru" && cd "$OUT_DIR" && "$library_compiler" build "$l.snru" --lib --emit-c "$l.c") >"$OUT_DIR/log" 2>&1; then
        total=$((total + 1))
        fail=$((fail + 1))
        echo "FAIL (library build): tests/library/$l.snru"
        head -20 "$OUT_DIR/log" | sed 's/^/    /'
        continue
    fi
    kinds="address,undefined"
    # ThreadSanitizer keeps what longjmp skips, and has no room for all of retain's calls.
    [ "$l" = retain ] || kinds="$kinds thread"
    for kind in $kinds; do
        total=$((total + 1))
        if ! ${CC:-cc} -w -g -O1 -fsanitize="$kind" -DSAANRU_SANITIZER_ALLOCATOR -I "$OUT_DIR" -Itests/library "$OUT_DIR/$l.c" "tests/library/${l}_host.c" \
            -o "$OUT_DIR/host" -lpthread -lm >"$OUT_DIR/log" 2>&1; then
            echo "FAIL (build $kind): tests/library/$l.snru"
            head -20 "$OUT_DIR/log" | sed 's/^/    /'
            fail=$((fail + 1))
            continue
        fi
        ASAN_OPTIONS=detect_leaks=0 "$OUT_DIR/host" >"$OUT_DIR/stdout" 2>"$OUT_DIR/stderr"
        status=$?
        if [ "$status" -ne 0 ] || [ -s "$OUT_DIR/stderr" ] || ! cmp -s "tests/library/${l}_c.out" "$OUT_DIR/stdout"; then
            echo "FAIL (sanitizer $kind): tests/library/$l.snru (exit $status)"
            head -20 "$OUT_DIR/stderr" | sed 's/^/    /'
            diff -u "tests/library/${l}_c.out" "$OUT_DIR/stdout" | head -30
            fail=$((fail + 1))
        fi
    done
done
echo "$((total - fail))/$total sanitizer configurations passed"
[ "$fail" -eq 0 ]
