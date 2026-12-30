#!/usr/bin/env bash
# Krait test suite.
#   tests/pass/*.kr          must run and match the .out file next to it
#   tests/fail/*.kr          must be rejected by the compiler (exit 1)
#   tests/runtime_fail/*.kr  must compile but fail at runtime (exit 2)
#   tests/native_fail/*.kr   the same for native code alone, with the .out file next to it
# When a C compiler is available, every program is also rebuilt with the C
# backend and its output must be byte-identical to the interpreter's.
set -uo pipefail
cd -P "$(dirname "$0")/.."

BIN=./target/release/krait
if [ ! -x "$BIN" ]; then
    echo "error: $BIN not found; run: cargo build --release" >&2
    exit 1
fi

fail=0
total=0
# What this machine cannot test. It is listed at the end, and with
# KRAIT_REQUIRE_ALL=1 (as in CI) it is a failure, except what starts with
# KRAIT_MAY_SKIP.
skipped=()
command -v cc >/dev/null 2>&1 || skipped+=("C backend (cc)")
command -v python3 >/dev/null 2>&1 || skipped+=("python3")
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
export KRAIT_CACHE="$TMP/cache"

for f in tests/pass/*.kr; do
    total=$((total + 1))
    expected="${f%.kr}.out"
    actual=$("$BIN" run --interp "$f" 2>&1)
    if [ "$actual" != "$(cat "$expected")" ]; then
        echo "FAIL (wrong output): $f"
        diff <(printf '%s\n' "$actual") "$expected" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
done

for f in tests/fail/*.kr; do
    total=$((total + 1))
    if "$BIN" run --interp "$f" >/dev/null 2>&1; then
        echo "FAIL (compiled but should not): $f"
        fail=$((fail + 1))
    fi
done

# The code of each of these, which agents and tools go by. Locales sort `_` differently.
total=$((total + 1))
codes=$(for f in tests/fail/*.kr; do
    echo "$(basename "$f" .kr) $("$BIN" check --json "$f" 2>/dev/null | sed -n 's/.*"code":"\(E_[A-Z_]*\)".*/\1/p' | sort -u | tr '\n' ' ' | sed 's/ $//')"
done | sed 's/ $//' | LC_ALL=C sort)
if ! diff <(printf '%s\n' "$codes") tests/fail/codes.txt >"$TMP/note"; then
    echo "FAIL (diagnostic codes changed; tests/fail/codes.txt has the expected ones)"
    head -20 "$TMP/note" | sed 's/^/    /'
    fail=$((fail + 1))
fi

for f in tests/runtime_fail/*.kr; do
    total=$((total + 1))
    "$BIN" run --interp "$f" >/dev/null 2>&1
    code=$?
    if [ "$code" -ne 2 ]; then
        echo "FAIL (expected runtime failure, exit 2, got $code): $f"
        fail=$((fail + 1))
    fi
done

# A `main` that returns a `Result`: an `Err` goes to stderr with exit status 1,
# an integer in `Ok` is the exit status. Both backends agree.
total=$((total + 1))
main_result_ok=1
for arg in "7" "x" ""; do
    case "$arg" in
        7) want_code=7; want_err="" ;;
        x) want_code=1; want_err="error: bad number x" ;;
        *) want_code=1; want_err="error: no argument" ;;
    esac
    for mode in "" "--interp"; do
        err=$("$BIN" run $mode tests/main/main_result.kr ${arg:+"$arg"} 2>&1 >"$TMP/main_result.out")
        code=$?
        if [ "$code" -ne "$want_code" ] || [ "$err" != "$want_err" ] || [ "$(cat "$TMP/main_result.out")" != "start" ]; then
            echo "FAIL (main returning a Result, argument '$arg' $mode): exit $code, $err"
            main_result_ok=0
        fi
    done
done
[ "$main_result_ok" -eq 1 ] || fail=$((fail + 1))

# Multi-file modules: interpreter output matches the recorded file, and the C
# backend agrees with the interpreter.
if [ -f tests/modules/main.kr ]; then
    total=$((total + 1))
    actual=$("$BIN" run --interp tests/modules/main.kr 2>&1)
    if [ "$actual" != "$(cat tests/modules/expected.out)" ]; then
        echo "FAIL (modules output)"
        diff <(printf '%s\n' "$actual") tests/modules/expected.out | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# KRAIT_PATH: module roots outside the project directory.
total=$((total + 1))
ABS_BIN="$PWD/target/release/krait"
ROOT_DIR="$PWD"
printf 'mod std;\n\nfn main() {\n    let parts = str_from("a,b,c").split(",");\n    println(parts.len());\n}\n' > "$TMP/path_prog.kr"
out=$(cd "$TMP" && KRAIT_PATH="$ROOT_DIR" "$ABS_BIN" run --interp path_prog.kr 2>&1)
if [ "$out" != "3" ]; then
    echo "FAIL (KRAIT_PATH): $out"
    fail=$((fail + 1))
fi

# [link] libraries from krait.toml are passed to the C compiler.
total=$((total + 1))
mkdir -p "$TMP/linkpkg/src"
printf '[package]\nname = "linkpkg"\nversion = "0.1.0"\nentry = "src/main.kr"\n\n[link]\nlibs = "m"\n' > "$TMP/linkpkg/krait.toml"
printf 'extern fn tgamma(x: f64) -> f64;\n\nfn main() {\n    println(tgamma(5.0));\n}\n' > "$TMP/linkpkg/src/main.kr"
if "$BIN" build "$TMP/linkpkg/src/main.kr" -o "$TMP/linkpkg/lp" >/dev/null 2>&1 && [ "$("$TMP/linkpkg/lp")" = "24.000000" ]; then
    :
else
    echo "FAIL (manifest [link] libraries)"
    fail=$((fail + 1))
fi

# Path dependencies from krait.toml, on both backends.
if [ -f tests/packages/app/src/main.kr ]; then
    total=$((total + 1))
    actual=$("$BIN" run --interp tests/packages/app/src/main.kr 2>&1)
    if [ "$actual" != "21" ]; then
        echo "FAIL (path dependency, interpreter): $actual"
        fail=$((fail + 1))
    fi
    total=$((total + 1))
    if "$BIN" build tests/packages/app/src/main.kr -o "$TMP/pkg_app" >/dev/null 2>&1 && [ "$("$TMP/pkg_app" 2>&1)" = "21" ]; then
        :
    else
        echo "FAIL (path dependency, native)"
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
        interp=$("$BIN" run --interp "$f" 2>&1)
        native=$("$TMP/$name" 2>&1)
        if [ "$interp" != "$native" ]; then
            echo "FAIL (backends disagree): $f"
            diff <(printf '%s\n' "$interp") <(printf '%s\n' "$native") | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    done
    # The parallel build must also agree with the interpreter. Memoized
    # functions run no tasks, so there is a build without that as well.
    for f in tests/pass/*.kr; do
        # One after the other, because some of them write files.
        interp=$("$BIN" run --interp "$f" 2>&1)
        native="there is no program"
        total=$((total + 1))
        "$BIN" build "$f" -o "$TMP/tasks" --parallel >/dev/null 2>&1 && native=$("$TMP/tasks" 2>&1)
        if [ "$interp" != "$native" ]; then
            echo "FAIL (parallel build without memoization disagrees): $f"
            diff <(printf '%s\n' "$interp") <(printf '%s\n' "$native") | sed 's/^/    /'
            fail=$((fail + 1))
        fi
        total=$((total + 1))
        name="par_$(basename "$f" .kr)"
        if ! "$BIN" build "$f" -o "$TMP/$name" --memoize --parallel >/dev/null 2>&1; then
            echo "FAIL (parallel build error): $f"
            fail=$((fail + 1))
            continue
        fi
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

# The Rust library example is built (if cargo is available) so that
# tests/native/rustlib.kr can link against it.
RUSTLIB_OK=0
if command -v cargo >/dev/null 2>&1 && [ -f examples/rustlib/Cargo.toml ]; then
    if cargo build --release --quiet --manifest-path examples/rustlib/Cargo.toml >/dev/null 2>&1 &&
        [ -f examples/rustlib/target/release/libkrait_rustlib.a ]; then
        RUSTLIB_OK=1
    fi
fi
[ "$RUSTLIB_OK" -eq 1 ] || skipped+=("Rust static library (cargo)")

. tests/languages.sh
[ "$PYTHON_OK" -eq 1 ] || skipped+=("Python in a program (a shared libpython of version 3.9 or newer)")
[ "$NODE_OK" -eq 1 ] || skipped+=("JavaScript in a program (Node.js 20.12 or newer)")

# Each package is a local fixture, so these cover install and restore offline.
if command -v python3 >/dev/null 2>&1 && command -v cc >/dev/null 2>&1; then
    for manager in pypi npm rust; do
        case "$manager" in
            pypi)
                [ "$PYTHON_OK" -eq 1 ] || continue
                if ! python3 -c 'import ensurepip, venv' 2>/dev/null; then
                    skipped+=("PyPI packages (venv)")
                    continue
                fi ;;
            npm)
                [ "$NODE_OK" -eq 1 ] || continue
                if ! command -v npm >/dev/null 2>&1; then
                    skipped+=("npm packages (npm)")
                    continue
                fi ;;
            rust)
                if ! command -v cargo >/dev/null 2>&1; then
                    skipped+=("Cargo packages (cargo)")
                    continue
                fi ;;
        esac
        total=$((total + 1))
        if ! python3 -B "tests/${manager}_packages.py" "$BIN" >"$TMP/packages.log" 2>&1; then
            echo "FAIL (install and call $manager packages)"
            cat "$TMP/packages.log"
            fail=$((fail + 1))
        fi
    done
fi

# Native-only programs (e.g. real C libraries with opaque handles): built and
# run with the C backend, compared against a recorded .out file, and the
# interpreter must reject them cleanly.
for f in tests/native/*.kr; do
    [ -e "$f" ] || continue
    name=$(basename "$f" .kr)
    if [ "$name" = "rustlib" ] && [ "$RUSTLIB_OK" -ne 1 ]; then
        continue
    fi
    has_languages "$name" || continue
    links=$(sed -n 's|^// link: *||p' "$f" | tr '\n' ' ')
    ccflags=$(cc_flags_of "$f")
    total=$((total + 1))
    link_flags=()
    for l in $links; do link_flags+=(--link "$l"); done
    if [ -n "$ccflags" ]; then
        link_flags+=(--cc-flags "$ccflags")
    fi
    # bash 3.2 (macOS) treats an empty array expansion as unbound under `set -u`.
    if [ ${#link_flags[@]} -gt 0 ]; then
        "$BIN" build "$f" -o "$TMP/$name" "${link_flags[@]}" >/dev/null 2>&1
        built=$?
    else
        "$BIN" build "$f" -o "$TMP/$name" >/dev/null 2>&1
        built=$?
    fi
    if [ "$built" -ne 0 ]; then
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
    "$BIN" run --interp "$f" >/dev/null 2>&1
    code=$?
    if [ "$code" -ne 2 ]; then
        echo "FAIL (interpreter should reject native-only program with exit 2, got $code): $f"
        fail=$((fail + 1))
    fi
done

# Programs that native code stops with an error that the interpreter has not, such as an
# exception of another language. The messages of JavaScript have whole paths.
for f in tests/native_fail/*.kr; do
    has_languages "$(basename "$f")" || continue
    total=$((total + 1))
    actual=$("$BIN" build "$f" -o "$TMP/stops" 2>&1 >/dev/null && "$TMP/stops" 2>&1)
    code=$?
    if [ "$code" -ne 2 ] || [ "${actual//$PWD\//}" != "$(cat "${f%.kr}.out")" ]; then
        echo "FAIL (native, expected a runtime failure, exit 2, got $code): $f"
        diff <(printf '%s\n' "${actual//$PWD\//}") "${f%.kr}.out" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
done

# Watch daemon: re-checks a file after it changes and reports its latency.
total=$((total + 1))
printf 'fn main() {\n    println(1);\n}\n' > "$TMP/w.kr"
"$BIN" check --watch --max-checks 2 "$TMP/w.kr" >/dev/null 2>"$TMP/w.log" &
WPID=$!
sleep 0.3
printf 'fn main() {\n    println(2);\n}\n' > "$TMP/w.kr"
if wait "$WPID" && grep -q "edit-to-diagnostic" "$TMP/w.log"; then
    :
else
    echo "FAIL (watch daemon)"
    sed 's/^/    /' "$TMP/w.log"
    fail=$((fail + 1))
fi

# ... and says the same as a check without --watch.
total=$((total + 1))
if ! python3 tests/watch_test.py "$BIN" >"$TMP/w.log" 2>&1; then
    echo "FAIL (watch: not the same as check)"
    sed 's/^/    /' "$TMP/w.log"
    fail=$((fail + 1))
fi

total=$((total + 1))
if ! python3 -B tests/incremental_test.py "$BIN" >"$TMP/w.log" 2>&1; then
    echo "FAIL (incremental and fresh declaration checks)"
    sed 's/^/    /' "$TMP/w.log"
    fail=$((fail + 1))
fi

# Unknown flags, missing values, arguments of the program, and what `run` says when
# it interprets.
total=$((total + 1))
if ! python3 -B tests/cli_test.py "$BIN" >"$TMP/w.log" 2>&1; then
    echo "FAIL (command line)"
    sed 's/^/    /' "$TMP/w.log"
    fail=$((fail + 1))
fi

# Workspace member operations, toolchain constraints and package effect ceilings.
total=$((total + 1))
if ! python3 -B tests/workspace_test.py "$BIN" >"$TMP/w.log" 2>&1; then
    echo "FAIL (workspace packages and effects)"
    sed 's/^/    /' "$TMP/w.log"
    fail=$((fail + 1))
fi

# Compare certificates with the exact guard identities in emitted C.
total=$((total + 1))
if ! python3 -B tests/lowering_test.py "$BIN" >"$TMP/w.log" 2>&1; then
    echo "FAIL (lowered guard evidence)"
    sed 's/^/    /' "$TMP/w.log"
    fail=$((fail + 1))
fi

# Packages: registries in folders and in git repositories, versions, the lock, publishing.
# It needs no network.
total=$((total + 1))
if ! command -v git >/dev/null 2>&1; then
    skipped+=("packages (git)")
elif ! python3 -B tests/registry_test.py "$BIN" >"$TMP/w.log" 2>&1; then
    echo "FAIL (packages)"
    sed 's/^/    /' "$TMP/w.log"
    fail=$((fail + 1))
fi

# What a wrong name, a template in `println` and uses that disagree are answered with.
total=$((total + 1))
if ! python3 -B tests/names_test.py "$BIN" >"$TMP/w.log" 2>&1; then
    echo "FAIL (names)"
    sed 's/^/    /' "$TMP/w.log"
    fail=$((fail + 1))
fi

# Sockets, TLS, the web server and its clients, against those of Python. What reads the
# requests of strangers has to be proved to stop with an error for none of them.
total=$((total + 1))
if ! "$BIN" check std/wire.kr --lib --no-traps --require-proved --allow-effects none >"$TMP/w.log" 2>&1; then
    echo "FAIL (the request reader is not proved)"
    sed 's/^/    /' "$TMP/w.log" | head -20
    fail=$((fail + 1))
fi
if command -v cc >/dev/null 2>&1; then
    total=$((total + 1))
    if ! python3 -B tests/net/connect_candidates.py "$BIN" >"$TMP/w.log" 2>&1; then
        echo "FAIL (connect candidates, deadline and cleanup)"
        sed 's/^/    /' "$TMP/w.log"
        fail=$((fail + 1))
    fi
    total=$((total + 1))
    if ! python3 -B tests/net_test.py --short >"$TMP/w.log" 2>&1; then
        echo "FAIL (network)"
        sed 's/^/    /' "$TMP/w.log" | head -60
        fail=$((fail + 1))
    fi
    command -v openssl >/dev/null 2>&1 || skipped+=("TLS (the openssl program)")
fi

# The guide's complete programs must still compile.
if command -v python3 >/dev/null 2>&1 && [ -f tests/guide_check.py ]; then
    total=$((total + 1))
    if ! python3 tests/guide_check.py >/dev/null 2>&1; then
        echo "FAIL (guide snippets)"
        python3 tests/guide_check.py 2>&1 | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# Random-program differential testing: the interpreter and the C backend must
# agree on generated programs. A short run in the suite; longer ones are
# `python3 tests/fuzz.py --runs 200`.
if command -v python3 >/dev/null 2>&1 && [ -f tests/fuzz.py ]; then
    total=$((total + 1))
    if ! python3 tests/fuzz.py --runs 8 --seed 7 >/dev/null 2>&1; then
        echo "FAIL (fuzz: backends disagree)"
        python3 tests/fuzz.py --runs 8 --seed 7 2>&1 | sed 's/^/    /' | head -20
        fail=$((fail + 1))
    fi
fi

# stdin_read_all with piped input, on both backends.
total=$((total + 1))
printf 'fn main() {\n    let input = stdin_read_all();\n    println(str_len(input));\n}\n' > "$TMP/stdin.kr"
a=$(printf 'hello world' | "$BIN" run --interp "$TMP/stdin.kr" 2>&1)
"$BIN" build "$TMP/stdin.kr" -o "$TMP/stdin_bin" >/dev/null 2>&1
b=$(printf 'hello world' | "$TMP/stdin_bin" 2>&1)
if [ "$a" != "11" ] || [ "$b" != "11" ]; then
    echo "FAIL (stdin_read_all: interpreter $a, native $b)"
    fail=$((fail + 1))
fi

# A line of any length, the last one without its end, and what is after it.
printf 'fn main() {\n    let s = read_line();\n    println(s.len(), read_line(), read_line(), "[", read_line(), "]");\n}\n' > "$TMP/line.kr"
awk 'BEGIN { for (i = 0; i < 3000; i++) printf "abcde"; printf "\n\nlast" }' > "$TMP/lines"
"$BIN" build "$TMP/line.kr" -o "$TMP/line_bin" >/dev/null 2>&1
for how in "$BIN run --interp $TMP/line.kr" "$TMP/line_bin"; do
    total=$((total + 1))
    a=$($how < "$TMP/lines" 2>&1)
    if [ "$a" != "15000  last [  ]" ]; then
        echo "FAIL (read_line: $how gives $a)"
        fail=$((fail + 1))
    fi
done

# Test runner: test_* functions run, pass and fail with the right statuses.
total=$((total + 1))
out=$("$BIN" test tests/runner/pass_test.kr 2>&1)
code=$?
if [ "$code" -ne 0 ] || ! printf '%s' "$out" | grep -q "3 test(s), 0 failed"; then
    echo "FAIL (krait test pass file)"
    printf '%s\n' "$out" | sed 's/^/    /'
    fail=$((fail + 1))
fi
total=$((total + 1))
out=$("$BIN" test tests/runner/fail_test.kr 2>&1)
code=$?
if [ "$code" -ne 1 ] || ! printf '%s' "$out" | grep -q "3 test(s), 2 failed"; then
    echo "FAIL (krait test fail file)"
    printf '%s\n' "$out" | sed 's/^/    /'
    fail=$((fail + 1))
fi
if command -v python3 >/dev/null 2>&1; then
    total=$((total + 1))
    "$BIN" test --json tests/runner/pass_test.kr 2>/dev/null | python3 -c '
import json, sys
lines = [json.loads(l) for l in sys.stdin if l.strip()]
assert any(x.get("status") == "ok" for x in lines), lines
assert lines[-1] == {"tests": 3, "failed": 0}, lines[-1]
' || {
        echo "FAIL (krait test --json)"
        fail=$((fail + 1))
    }
fi

# Exit status parity: main's integer return value is the process exit code,
# in both the interpreter and a native build.
total=$((total + 1))
printf 'fn main() -> i64 {\n    return 3;\n}\n' > "$TMP/exit3.kr"
"$BIN" run --interp "$TMP/exit3.kr" >/dev/null 2>&1
icode=$?
"$BIN" build "$TMP/exit3.kr" -o "$TMP/exit3" >/dev/null 2>&1
"$TMP/exit3" >/dev/null 2>&1
ncode=$?
if [ "$icode" -ne 3 ] || [ "$ncode" -ne 3 ]; then
    echo "FAIL (exit status: interpreter $icode, native $ncode, expected 3)"
    fail=$((fail + 1))
fi

# Prover soundness fuzzing: random functions with contracts. Any clause that
# `krait contracts` reports as proved must not be violated at run time.
if command -v python3 >/dev/null 2>&1 && [ -f tests/prove_fuzz.py ]; then
    total=$((total + 1))
    if ! python3 tests/prove_fuzz.py --runs 12 --seed 3 >/dev/null 2>&1; then
        echo "FAIL (prove_fuzz: a proved clause was violated)"
        python3 tests/prove_fuzz.py --runs 12 --seed 3 2>&1 | sed 's/^/    /' | head -30
        fail=$((fail + 1))
    fi
fi

# The formatter must be idempotent and must not change program behaviour.
for f in tests/pass/*.kr examples/*.kr; do
    [ -e "$f" ] || continue
    total=$((total + 1))
    cp "$f" "$TMP/fmt_a.kr"
    "$BIN" fmt --write "$TMP/fmt_a.kr" >/dev/null 2>&1
    "$BIN" fmt "$TMP/fmt_a.kr" > "$TMP/fmt_b.kr" 2>&1
    if ! diff -q "$TMP/fmt_a.kr" "$TMP/fmt_b.kr" >/dev/null; then
        echo "FAIL (fmt not idempotent): $f"
        fail=$((fail + 1))
        continue
    fi
    before=$("$BIN" run --interp "$f" 2>&1 </dev/null)
    after=$("$BIN" run --interp "$TMP/fmt_a.kr" 2>&1 </dev/null)
    if [ "$before" != "$after" ]; then
        echo "FAIL (fmt changed behaviour): $f"
        diff <(printf '%s\n' "$before") <(printf '%s\n' "$after") | sed 's/^/    /'
        fail=$((fail + 1))
    fi
done

# The same for files that need C, a host or another file: `fmt` compares the
# program it wrote with the one it read, and fails if they differ.
total=$((total + 1))
bad=""
while IFS= read -r f; do
    "$BIN" fmt "$f" > "$TMP/fmt_a.kr" 2>/dev/null && "$BIN" fmt "$TMP/fmt_a.kr" 2>/dev/null |
        cmp -s - "$TMP/fmt_a.kr" || bad="$bad $f"
done < <(find std examples tests benchmarks -name '*.kr' -not -path 'tests/fail/*')
for f in tests/fmt/*.out; do
    "$BIN" fmt "${f%.out}.kr" | diff - "$f" || bad="$bad $f"
done
if [ -n "$bad" ]; then
    echo "FAIL (fmt changes the program):$bad"
    fail=$((fail + 1))
fi

# Lines, blank lines and comments are the author's: code that is in order stays as it is.
total=$((total + 1))
bad=""
for f in tests/fmt/layout.kr tests/fmt/languages.kr std/*.kr std/*/*.kr examples/*.kr examples/*/*.kr benchmarks/real/*.kr benchmarks/web/*.kr; do
    "$BIN" fmt "$f" | cmp -s - "$f" || bad="$bad $f"
done
if [ -n "$bad" ]; then
    echo "FAIL (fmt moves something in:$bad)"
    fail=$((fail + 1))
fi

# The binary alone, in an empty folder.
total=$((total + 1))
if ! sh tests/try.sh "$BIN" >"$TMP/note" 2>&1; then
    echo "FAIL (outside of the repository)"
    sed 's/^/    /' "$TMP/note"
    fail=$((fail + 1))
fi

# Loop invariants: the ensures of tests/pass/loop_invariants.kr is proved only
# with the invariants, and a false contract after a loop must NOT be proved.
total=$((total + 1))
with_inv=$("$BIN" contracts tests/pass/loop_invariants.kr 2>&1 | grep -c 'ensures      result >= 0  \[proved: interval\]')
without_inv=$(sed 's/invariant { i >= 0 }//; s/invariant { total >= 0 }//' tests/pass/loop_invariants.kr > "$TMP/noinv.kr"; "$BIN" contracts "$TMP/noinv.kr" 2>&1 | grep -c 'ensures      result >= 0  \[proved: interval\]')
false_proved=$("$BIN" contracts tests/fail/invariant_unsound.kr 2>&1 | grep -c 'ensures      result == 0  \[proved')
if [ "$with_inv" -ne 1 ] || [ "$without_inv" -ne 0 ] || [ "$false_proved" -ne 0 ]; then
    echo "FAIL (loop invariant proving: with=$with_inv without=$without_inv false_proved=$false_proved)"
    fail=$((fail + 1))
fi
for f in tests/fail/invariant_entry.kr tests/fail/invariant_preserve.kr; do
    total=$((total + 1))
    if "$BIN" run --interp "$f" >/dev/null 2>&1; then
        echo "FAIL (invariant should be rejected): $f"
        fail=$((fail + 1))
    fi
done

# Proof explanations: the report says which rule discharged each clause, and
# --json is machine-readable.
total=$((total + 1))
expl=$("$BIN" contracts tests/pass/features.kr 2>&1)
if ! printf '%s' "$expl" | grep -q 'requires     true  \[proved: constant\]' ||
    ! printf '%s' "$expl" | grep -q 'ensures      result >= 0  \[proved: interval\]'; then
    echo "FAIL (proof explanations)"
    printf '%s\n' "$expl" | sed 's/^/    /'
    fail=$((fail + 1))
fi
if command -v python3 >/dev/null 2>&1; then
    total=$((total + 1))
    "$BIN" contracts --json tests/pass/linear_contracts.kr 2>/dev/null | python3 -c '
import json, sys
reports = [json.loads(l) for l in sys.stdin if l.strip()]
assert reports, "no reports"
lin = [r for r in reports if r["text"] == "result == a + b"][0]
assert lin["status"] == "proved" and lin["rule"] == "linear", lin
rt = [r for r in reports if r["fn"] == "not_proved" and r["kind"] == "ensures"][0]
assert rt["status"] == "runtime-checked" and rt["rule"] == "runtime", rt
' || {
        echo "FAIL (contracts --json)"
        fail=$((fail + 1))
    }
fi

# Linear/SMT-based bounds and overflow elimination: with compound linear
# assumptions the generated C has no bounds check in pick() and no checked add in
# add_bounded()'s return; an unconstrained function keeps its checks.
total=$((total + 1))
"$BIN" build tests/pass/linear_elimination.kr -o "$TMP/linelim" --emit-c "$TMP/linelim.c" >/dev/null 2>&1
pick_body=$(sed -n '/^static inline int64_t krait_f_pick(/,/^}/p' "$TMP/linelim.c")
add_body=$(sed -n '/^static inline int64_t krait_f_add_5f_bounded(/,/^}/p' "$TMP/linelim.c")
if printf '%s' "$pick_body" | grep -q 'krait_idx(' ||
    printf '%s' "$add_body" | grep '__kresult' | grep -q 'krait_add_i(' ||
    ! printf '%s' "$add_body" | grep -q '(int64_t)(v_x) + (int64_t)(v_y)'; then
    echo "FAIL (linear-based check elimination)"
    printf '%s\n' "$pick_body" | sed 's/^/    /'
    printf '%s\n' "$add_body" | sed 's/^/    /'
    fail=$((fail + 1))
fi
total=$((total + 1))
cat > "$TMP/unbounded.kr" <<'KR'
fn pick(a: &[i64; 4], x: i64) -> i64 {
    return a[x];
}

fn main() {
    let a = [1, 2, 3, 4];
    println(pick(&a, 1));
}
KR
"$BIN" build "$TMP/unbounded.kr" -o "$TMP/unbounded" --emit-c "$TMP/unbounded.c" >/dev/null 2>&1
if ! sed -n '/^static inline int64_t krait_f_pick(/,/^}/p' "$TMP/unbounded.c" | grep -q 'krait_idx('; then
    echo "FAIL (unconstrained index must keep its bounds check)"
    fail=$((fail + 1))
fi

# Linear arithmetic proving: clauses needing linear reasoning are proved, and a
# clause that is merely not provable stays runtime-checked.
total=$((total + 1))
lin_proved=$("$BIN" contracts tests/pass/linear_contracts.kr 2>&1 | grep -c 'ensures      result == a + b  \[proved: linear\]')
lin_ge=$("$BIN" contracts tests/pass/linear_contracts.kr 2>&1 | grep -c 'ensures      result >= b  \[proved: linear\]')
lin_comm=$("$BIN" contracts tests/pass/linear_contracts.kr 2>&1 | grep -c 'ensures      result == b + a  \[proved: linear\]')
lin_neg=$("$BIN" contracts tests/pass/linear_contracts.kr 2>&1 | grep -c 'ensures      result == x  \[proved: linear\]')
lin_not=$("$BIN" contracts tests/pass/linear_contracts.kr 2>&1 | grep -c 'not_proved ensures      result >= 1  \[runtime-checked\]')
if [ "$lin_proved" -ne 1 ] || [ "$lin_ge" -ne 1 ] || [ "$lin_comm" -ne 1 ] || [ "$lin_neg" -ne 1 ] || [ "$lin_not" -ne 1 ]; then
    echo "FAIL (linear proving: sum=$lin_proved ge=$lin_ge comm=$lin_comm dneg=$lin_neg unproved=$lin_not)"
    "$BIN" contracts tests/pass/linear_contracts.kr 2>&1 | sed 's/^/    /'
    fail=$((fail + 1))
fi

# Integer-aware proving: strict facts imply strict conclusions, x >= 0 && x != 0
# tightens to x >= 1, and non-strict assumptions do NOT prove strict conclusions.
total=$((total + 1))
intrep=$("$BIN" contracts tests/pass/integer_contracts.kr 2>&1)
a1=$(printf '%s\n' "$intrep" | grep -c 'ensures      b >= a + 1  \[proved: linear\]')
a2=$(printf '%s\n' "$intrep" | grep -c 'ensures      result != 0  \[proved: interval\]')
a3=$(printf '%s\n' "$intrep" | grep -c 'ensures      x >= 1  \[proved: interval\]')
if [ "$a1" -ne 1 ] || [ "$a2" -ne 1 ] || [ "$a3" -ne 1 ]; then
    echo "FAIL (integer contract proving: strict=$a1 nonzero=$a2 atleast=$a3)"
    printf '%s\n' "$intrep" | sed 's/^/    /'
    fail=$((fail + 1))
fi
total=$((total + 1))
cat > "$TMP/nonstrict.kr" <<'KR'
fn f(a: i64, b: i64) -> i64
    requires { a <= b }
    ensures { b >= a + 1 }
{
    return 0;
}

fn g(x: i64) -> i64
    requires { x >= 0 }
    ensures { x >= 1 }
{
    return x;
}

fn main() {
    println(f(1, 2));
    println(g(3));
}
KR
nonstrict=$("$BIN" contracts "$TMP/nonstrict.kr" 2>&1 | grep -c '\[proved')
if [ "$nonstrict" -ne 2 ]; then
    echo "FAIL (non-strict assumptions must not prove strict conclusions; proved lines: $nonstrict)"
    "$BIN" contracts "$TMP/nonstrict.kr" 2>&1 | sed 's/^/    /'
    fail=$((fail + 1))
fi

# Optional SMT backend: with a solver (KRAIT_SMT or z3 on PATH) the nonlinear
# contracts are proved with rule "smt"; without one they stay runtime-checked.
total=$((total + 1))
solver_ok=0
if [ -n "${KRAIT_SMT:-}" ] && [ -x "$KRAIT_SMT" ]; then
    solver_ok=1
elif command -v z3 >/dev/null 2>&1; then
    solver_ok=1
fi
[ "$solver_ok" -eq 1 ] || skipped+=("SMT proofs (z3)")
smt_rep=$("$BIN" contracts tests/pass/smt_contracts.kr 2>&1)
if [ "$solver_ok" -eq 1 ]; then
    a=$(printf '%s\n' "$smt_rep" | grep -c 'ensures      result >= x  \[proved: smt\]')
    b=$(printf '%s\n' "$smt_rep" | grep -c 'ensures      result >= y + 1  \[proved: smt\]')
    if [ "$a" -ne 1 ] || [ "$b" -ne 1 ]; then
        echo "FAIL (SMT proving: left=$a right=$b)"
        printf '%s\n' "$smt_rep" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
else
    a=$(printf '%s\n' "$smt_rep" | grep -c '\[runtime-checked\]')
    if [ "$a" -lt 2 ]; then
        echo "FAIL (without a solver SMT clauses must be runtime-checked)"
        printf '%s\n' "$smt_rep" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# Some questions about products have no end, so the solver gets a few seconds.
if [ "$solver_ok" -eq 1 ]; then
    total=$((total + 1))
    cat > "$TMP/cubes.kr" <<'EOF'
fn cubes(a: i64, b: i64, c: i64) -> bool
    requires { a > 0 && b > 0 && c > 0 && a < 1000 && b < 1000 && c < 1000 }
    ensures { a * a * a + b * b * b != c * c * c }
{
    true
}
fn main() { println(cubes(1, 2, 3)); }
EOF
    if ! perl -e 'alarm 60; exec @ARGV' "$BIN" check "$TMP/cubes.kr" >/dev/null 2>&1; then
        echo "FAIL (a check waits for a solver that never answers)"
        fail=$((fail + 1))
    fi
fi

# One that calls everything proved makes a wrong invariant count, and only that. No index is
# used without a check because of it, and contracts are still checked.
total=$((total + 1))
printf '#!/bin/sh\ncat >/dev/null\necho unsat\n' > "$TMP/liar.sh"
chmod +x "$TMP/liar.sh"
cat > "$TMP/lie.kr" <<'EOF'
mod std;
fn sum(from: i64) -> i64 {
    let a = [1, 2, 3, 4];
    let mut i = from;
    let mut s = 0;
    while i < 4
        invariant { i >= 0 }
    {
        s = (s ^ a[i]) & 7;
        i += 1;
    }
    s
}
fn small(n: i64) -> i64 ensures { result >= 0 && result < 4 } { n }
fn at(n: i64) -> i64 { let a = [1, 2, 3, 4]; a[small(n)] }
fn main() {
    println(std::task::attempt(|| -> i64 { sum(0 - 5) }));
    println(std::task::attempt(|| -> i64 { at(0 - 5) }));
}
EOF
for how in "" --interp; do
    # shellcheck disable=SC2086
    KRAIT_SMT="$TMP/liar.sh" "$BIN" run $how "$TMP/lie.kr" 2>&1 | grep -c '::Err(bounds in `sum`: index -5 out\|::Err(contract in `small`: post'
done > "$TMP/note"
if [ "$(tr '\n' ' ' < "$TMP/note")" != "2 2 " ]; then
    echo "FAIL (a solver that lies switches off a check)"
    KRAIT_SMT="$TMP/liar.sh" "$BIN" run "$TMP/lie.kr" 2>&1 | sed 's/^/    /'
    fail=$((fail + 1))
fi

# Starting it takes longer than a check, so it is asked about nothing but claims that are
# open: none in a program without any, nor in one in which all are proved.
total=$((total + 1))
printf '#!/bin/sh\ncat >/dev/null\necho asked >> "%s"\necho unknown\n' "$TMP/asked" > "$TMP/solver.sh"
chmod +x "$TMP/solver.sh"
KRAIT_SMT="$TMP/solver.sh" "$BIN" check benchmarks/real/gunzip.kr >/dev/null 2>&1
KRAIT_SMT="$TMP/solver.sh" "$BIN" check benchmarks/real/http.kr --lib >/dev/null 2>&1
# What is open in the library is no question of the program.
KRAIT_SMT="$TMP/solver.sh" "$BIN" check examples/web/main.kr >/dev/null 2>&1
few=$(cat "$TMP/asked" 2>/dev/null | wc -l | tr -d ' ')
KRAIT_SMT="$TMP/solver.sh" "$BIN" check tests/pass/smt_contracts.kr >/dev/null 2>&1
if [ "$few" -ne 0 ] || [ ! -s "$TMP/asked" ]; then
    echo "FAIL (the solver is asked $few questions that need no answer)"
    fail=$((fail + 1))
fi

# What the program does not use of the library is left out, and the rest is complete.
total=$((total + 1))
for f in examples/closures.kr examples/web/main.kr examples/ui/*/src/main.kr tests/net/client.kr tests/net/js.kr tests/net/python.kr; do
    KRAIT_DEBUG=1 "$ABS_BIN" check "$f" 2>&1 | grep 'again with all of the library' | sed "s|^|    $f: |"
done > "$TMP/note"
if [ -s "$TMP/note" ]; then
    echo "FAIL (the library is checked twice)"
    head -20 "$TMP/note"
    fail=$((fail + 1))
fi

# Running sums are proved not to overflow.
total=$((total + 1))
if "$BIN" proofs tests/pass/running_sums.kr | grep '\[unproved\]'; then
    echo "FAIL (every addition of running_sums.kr should be proved)"
    fail=$((fail + 1))
fi

# Bounds elimination for a square: 0 <= x*x < 4 for x in [-1,1].
total=$((total + 1))
"$BIN" build tests/pass/smt_bounds.kr -o "$TMP/smtbounds" --cc-flags "" >/dev/null 2>&1
"$BIN" build tests/pass/smt_bounds.kr -o "$TMP/smtbounds" --emit-c "$TMP/smtbounds.c" >/dev/null 2>&1
sq_checks=$(sed -n '/^static inline int64_t krait_f_pick_5f_sq(/,/^}/p' "$TMP/smtbounds.c" | grep -c 'krait_idx(')
if [ "$sq_checks" -ne 0 ]; then
    echo "FAIL (the index is a square below 4, but its check remains: $sq_checks)"
    fail=$((fail + 1))
fi

# --require-proved: every ensures and every call-site precondition must be
# statically discharged.
total=$((total + 1))
if ! "$BIN" check --require-proved tests/pass/features.kr >/dev/null 2>&1; then
    echo "FAIL (check --require-proved should pass for a fully proved file)"
    fail=$((fail + 1))
fi
total=$((total + 1))
"$BIN" check --require-proved tests/pass/smt_contracts.kr >/dev/null 2>&1
rp_code=$?
if [ "$solver_ok" -eq 1 ]; then
    if [ "$rp_code" -ne 0 ]; then
        echo "FAIL (--require-proved should pass with an SMT solver, got $rp_code)"
        fail=$((fail + 1))
    fi
else
    if [ "$rp_code" -ne 1 ]; then
        echo "FAIL (--require-proved should reject unproved clauses, got $rp_code)"
        fail=$((fail + 1))
    fi
fi
total=$((total + 1))
rp_json=$("$BIN" check --json --require-proved tests/fail/invariant_unsound.kr 2>/dev/null)
if ! printf '%s' "$rp_json" | grep -q '"code":"E_UNPROVED_CONTRACT"'; then
    echo "FAIL (--require-proved JSON diagnostic)"
    fail=$((fail + 1))
fi

# Modular preconditions: calls whose preconditions are proved are reported, and
# a call with a provably false precondition is a compile error.
total=$((total + 1))
call_proofs=$("$BIN" contracts tests/pass/modular_contracts.kr 2>&1 | grep -c 'scale -> checked_div call .*\[proved: interval\]')
main_proofs=$("$BIN" contracts tests/pass/modular_contracts.kr 2>&1 | grep -c 'main -> scale call .*\[proved: interval\]')
if [ "$call_proofs" -ne 1 ] || [ "$main_proofs" -ne 1 ]; then
    echo "FAIL (modular precondition proving: scale->checked_div=$call_proofs main->scale=$main_proofs)"
    "$BIN" contracts tests/pass/modular_contracts.kr 2>&1 | sed 's/^/    /'
    fail=$((fail + 1))
fi
total=$((total + 1))
if "$BIN" check tests/fail/precondition_violated.kr >/dev/null 2>&1; then
    echo "FAIL (provably false precondition should be rejected)"
    fail=$((fail + 1))
fi

# Interval soundness: abs over [-10, 3] proves <= 10 (not <= 3), and division
# by a negative constant does not prove a positive bound.
total=$((total + 1))
int_rep=$("$BIN" contracts tests/pass/interval_contracts.kr 2>&1)
abs_ok=$(printf '%s\n' "$int_rep" | grep -c 'abs_range ensures      result <= 10  \[proved: interval\]')
abs_bad=$(printf '%s\n' "$int_rep" | grep -c 'abs_small ensures      result <= 3  \[runtime-checked\]')
div_bad=$(printf '%s\n' "$int_rep" | grep -c 'div_neg  ensures      result <= 0  \[runtime-checked\]')
if [ "$abs_ok" -ne 1 ] || [ "$abs_bad" -ne 1 ] || [ "$div_bad" -ne 1 ]; then
    echo "FAIL (interval soundness: abs_ok=$abs_ok abs_bad=$abs_bad div_bad=$div_bad)"
    printf '%s\n' "$int_rep" | sed 's/^/    /'
    fail=$((fail + 1))
fi

# Rust unit tests for the compiler itself (interval arithmetic soundness).
if command -v cargo >/dev/null 2>&1; then
    total=$((total + 1))
    if ! cargo test --release --quiet >/dev/null 2>&1; then
        echo "FAIL (cargo test)"
        cargo test --release 2>&1 | tail -20 | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# Static contract proving: range analysis must discharge the provable clauses
# and leave the precondition (which is assumed, not proved) runtime-checked.
total=$((total + 1))
proofs=$("$BIN" contracts tests/pass/provable.kr 2>&1)
proved=$(printf '%s\n' "$proofs" | grep -c '\[proved')
if [ "$proved" -lt 5 ]; then
    echo "FAIL (static proving: expected at least 5 proved clauses, got $proved)"
    printf '%s\n' "$proofs" | sed 's/^/    /'
    fail=$((fail + 1))
fi

# Proved ranges must remove the checks: this program's checked build has no
# overflow or bounds helpers in its body.
total=$((total + 1))
if "$BIN" build tests/pass/checked_arith.kr -o "$TMP/ca" --emit-c "$TMP/ca.c" >/dev/null 2>&1; then
    body=$(sed -n '/^static inline krait_unit krait_f_main() {/,$p' "$TMP/ca.c")
    if printf '%s' "$body" | grep -qE 'krait_(add|sub|mul)_i\(|krait_idx\('; then
        echo "FAIL (checked build still emits checks for proved arithmetic)"
        printf '%s\n' "$body" | grep -E 'krait_(add|sub|mul)_i\(|krait_idx\(' | sed 's/^/    /'
        fail=$((fail + 1))
    fi
else
    echo "FAIL (could not build checked_arith)"
    fail=$((fail + 1))
fi

# Language server: a scripted session (initialize, diagnostics, hover,
# definition, shutdown) over real JSON-RPC framing.
if command -v python3 >/dev/null 2>&1; then
    total=$((total + 1))
    if ! python3 tests/lsp_test.py >/dev/null 2>&1; then
        echo "FAIL (lsp session)"
        python3 tests/lsp_test.py 2>&1 | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# krait bind: C code gets and gives what the declarations say, and what is left out has a
# reason. Without a C compiler the header is read as it is.
total=$((total + 1))
bad=""
mkdir -p "$TMP/bind"
cp tests/bind/use.kr "$TMP/bind/"
"$BIN" bind tests/bind/sample.h --out "$TMP/bind/sample.kr" 2>"$TMP/note" || bad="$bad status"
grep -q '^20 function(s) bound, 4 left out$' "$TMP/note" || bad="$bad count"
out=$("$BIN" run "$TMP/bind/use.kr" --cc-flags tests/bind/sample.c 2>&1)
[ "$out" = "$(cat tests/bind/use.out)" ] || bad="$bad calls"
for line in 'extern fn sample_hash(text: CStr, len: u64) -> u64;' 'extern fn sample_name(id: i32) -> Ptr;' \
    'extern fn sample_open(path: CStr, mode: i32) -> Ptr;' 'extern fn sample_move(in_: &mut SamplePoint, match_: f64);' \
    '// sample_log: it takes `...`; put a C function of your own around it' '// sample_long: it gives back a `long double`'; do
    grep -qxF "$line" "$TMP/bind/sample.kr" || bad="$bad [$line]"
done
CC=no-such-compiler "$BIN" bind tests/bind/sample.h 2>/dev/null | grep -qxF 'extern fn sample_add(a: i32, b: i32) -> i32;' || bad="$bad plain"
"$BIN" bind no-such.h >/dev/null 2>&1 && bad="$bad missing"
# A header of the system, by its name.
"$BIN" bind math.h --only hypot 2>/dev/null | grep -q '^extern fn hypot(.*: f64, .*: f64) -> f64;$' || bad="$bad math.h"
if [ -n "$bad" ]; then
    echo "FAIL (krait bind:$bad)"
    printf '%s\n' "$out" | sed 's/^/    /'
    fail=$((fail + 1))
fi

# krait doc: renders Markdown from /// and //! comments, and doc comments do
# not disturb checking, running or formatting.
total=$((total + 1))
doc=$("$BIN" doc tests/doc/sample.kr 2>&1)
if ! printf '%s' "$doc" | grep -q '^# sample$' ||
    ! printf '%s' "$doc" | grep -q 'A small documented module used to test' ||
    ! printf '%s' "$doc" | grep -q '### `struct Point`' ||
    ! printf '%s' "$doc" | grep -q '### `fn add(a: i64, b: i64) -> i64`' ||
    ! printf '%s' "$doc" | grep -q '### `fn id<T>(x: T) -> T`' ||
    ! printf '%s' "$doc" | grep -q 'Shows the point as'; then
    echo "FAIL (krait doc)"
    printf '%s\n' "$doc" | sed 's/^/    /' | head -20
    fail=$((fail + 1))
fi
total=$((total + 1))
if ! "$BIN" doc tests/doc/languages.kr | diff - tests/doc/languages.md; then
    echo "FAIL (krait doc: tasks and functions of other languages)"
    fail=$((fail + 1))
fi
total=$((total + 1))
"$BIN" doc tests/doc/sample.kr --out "$TMP/krait_docs" >/dev/null 2>&1
if [ ! -f "$TMP/krait_docs/sample.md" ]; then
    echo "FAIL (krait doc --out)"
    fail=$((fail + 1))
fi

# Machine-readable diagnostics for agents: valid JSON, with file and phase.
if command -v python3 >/dev/null 2>&1; then
    total=$((total + 1))
    out=$("$BIN" check --json tests/fail/move_error.kr 2>/dev/null)
    if ! printf '%s' "$out" | python3 -c '
import json, sys
diag = json.loads(sys.stdin.read())
assert diag["phase"] == "check", diag
assert diag["code"] == "E_MOVED_VALUE", diag
assert diag["file"].endswith("move_error.kr"), diag
assert diag["line"] > 0 and diag["col"] > 0, diag
assert "moved value" in diag["message"], diag
'; then
        echo "FAIL (--json diagnostics)"
        printf '    %s\n' "$out"
        fail=$((fail + 1))
    fi
fi

# Targets: the native target must build and run; the other Apple architecture
# must at least produce a binary of the right architecture.
if [ "$(uname -s)" = "Darwin" ]; then
    total=$((total + 1))
    if "$BIN" build tests/pass/hello.kr -o "$TMP/hello_arm" --target aarch64-apple-darwin >/dev/null 2>&1; then
        if [ "$("$TMP/hello_arm" 2>&1)" != "$(cat tests/pass/hello.out)" ]; then
            echo "FAIL (arm64 target output)"
            fail=$((fail + 1))
        fi
    else
        echo "FAIL (arm64 target build)"
        fail=$((fail + 1))
    fi
    total=$((total + 1))
    if "$BIN" build tests/pass/hello.kr -o "$TMP/hello_x86" --target x86_64-apple-darwin >/dev/null 2>&1 &&
        file "$TMP/hello_x86" | grep -q x86_64; then
        :
    else
        echo "FAIL (x86_64 target build)"
        fail=$((fail + 1))
    fi
    total=$((total + 1))
    if "$BIN" build tests/pass/hello.kr -o "$TMP/hello_bad" --target no-such-target >/dev/null 2>&1; then
        echo "FAIL (unknown target should be rejected)"
        fail=$((fail + 1))
    fi
fi

# Random loops, borrows, casts and narrow integers on both backends.
if command -v cc >/dev/null 2>&1; then
    total=$((total + 1))
    if ! out=$(python3 tests/state_fuzz.py --runs 60 2>&1); then
        echo "FAIL (state fuzz)"
        printf '%s\n' "$out" | head -40
        fail=$((fail + 1))
    fi
fi

# Layout: trees of boxes whose places are those in a browser. `tests/ui/css_compare.py` found that
# out and wrote them down.
total=$((total + 1))
if ! "$BIN" run --interp tests/ui/places.kr <tests/ui/trees.txt 2>&1 | cmp -s - tests/ui/trees.out; then
    echo "FAIL (layout, interpreted)"
    fail=$((fail + 1))
fi
if command -v cc >/dev/null 2>&1; then
    total=$((total + 1))
    if ! "$BIN" run tests/ui/places.kr <tests/ui/trees.txt 2>&1 | cmp -s - tests/ui/trees.out; then
        echo "FAIL (layout, native)"
        fail=$((fail + 1))
    fi
fi

# How much a window does after each kind of event: not more than before. And many random events
# for a `list`, which take the interpreter too long.
if command -v cc >/dev/null 2>&1; then
    total=$((total + 2))
    if ! "$BIN" run benchmarks/ui/bench.kr 2>&1 | cmp -s - benchmarks/ui/bench.out; then
        echo "FAIL (work of a window)"
        fail=$((fail + 1))
    fi
    if ! "$BIN" run tests/pass/ui_list.kr 1000 2>&1 | cmp -s - tests/pass/ui_list.out; then
        echo "FAIL (random lists)"
        fail=$((fail + 1))
    fi
fi

case "$BIN" in /*) FULL="$BIN" ;; *) FULL="$PWD/$BIN" ;; esac
# Windows with events as from a user, on macOS on the screen and on Linux without one, where Vulkan
# may draw on the CPU. `window TITLE PROGRAM PLAY [ARGUMENT]` plays PLAY.txt and compares what the
# program says with PLAY_expected.txt, or on Linux with PLAY_expected.linux.txt if that is there.
window() {
    local want="$W/$3_expected.txt"
    [ "$SYSTEM" = Linux ] && [ -f "${want%.txt}.linux.txt" ] && want="${want%.txt}.linux.txt"
    total=$((total + 1))
    "$BIN" build "$W/$2.kr" -o "$TMP/window" >"$TMP/note" 2>&1 &&
        KRAIT_UI_PLAY="$(sed "s#SHOT#$TMP/shot#" "$W/$3.txt" | tr '\n' ';')" "$TMP/window" ${4:+"$4"} >"$TMP/said" 2>&1
    sed "s#$TMP/##" "$TMP/said" | cmp -s - "$want" && return
    echo "FAIL ($1)"
    fail=$((fail + 1))
}
seen() { # what, a command
    local what="$1"
    shift
    total=$((total + 1))
    "$@" >"$TMP/note" 2>&1 && return
    echo "FAIL ($what)"
    sed 's/^/    | /' "$TMP/note"
    fail=$((fail + 1))
}
W=tests/ui/window
SYSTEM=$(uname)
windows=no
if [ "$SYSTEM" = Darwin ]; then
    windows=yes
elif [ "$SYSTEM" = Linux ] && command -v cc >/dev/null 2>&1; then
    # A font that is the same everywhere, and the keys that the plays have.
    unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY
    export KRAIT_UI_FONT="DejaVu Sans" KRAIT_UI_MONO="DejaVu Sans Mono" KRAIT_UI_KEYS=mac
    "$BIN" build "$W/main.kr" -o "$TMP/window" >"$TMP/note" 2>&1
    if KRAIT_UI_PLAY=quit "$TMP/window" >/dev/null 2>"$TMP/note"; then windows=yes; else skipped+=("windows ($(head -1 "$TMP/note"))"); fi
fi
if [ "$windows" = yes ]; then
    window "window" main events
    seen "picture of a window" [ -s "$TMP/shot" ]
    # Typing in several lines, undo, the Edit menu, and the bars at the side.
    window "editing in a window" edit edit
    # Glass, 3D and what is on its way: where the pointer finds things, and that there are pictures.
    window "looks of a window" looks looks
    seen "pictures of looks" [ -s "$TMP/shot3.png" ]
    # A dialog, a window on glass without a title, and questions of the system.
    window "dialog in a window" dialog dialog
    # Several windows: each with its own size, focus, dialog, menu and question, and closed while something is open in it.
    window "several windows" windows windows
    window "veto and save on application quit" quit quit
    window "visual selection in input and textarea" bidi bidi
    seen "shaped caret and queued input" sh "$W/input.sh" "$TMP/window-input"
    seen "pictures of several windows" python3 -B "$W/windows.py" "$TMP/shot1.png" "$TMP/shot2.png" "$TMP/shot3.png"
    # The menu bar, context menus, dropdowns and shortcuts. No menu is shown, only what would be in it.
    window "menus of a window" menu menu
    # Words that are selected, and the menu of a field. Then with the keys of Linux.
    window "selecting in a window" select select
    KRAIT_UI_KEYS=linux window "selecting with the keys of Linux" select select_linux
    window "window with tasks" tasks tasks
    # A call of C that takes 700 ms, on a thread that a task waits for: input arrives and is shown meanwhile.
    window "window with a worker" worker worker
    # Several frames while the system is busy: the newest one has to be on the screen, not only drawn.
    if [ "$SYSTEM" = Darwin ]; then window "newest frame of a window" newest newest; fi
    # Icons and images: the script writes them, and looks at what the window made of them.
    mkdir -p "$TMP/pictures"
    python3 -B "$W/pictures/pictures.py" make "$TMP/pictures"
    window "window with icons and images" pictures/main pictures/events "$TMP/pictures"
    seen "pictures of icons and images" python3 -B "$W/pictures/pictures.py" check "$TMP/shot"
    # Matrices, gradients, blend modes, pictures that move, and planes that go through each other.
    python3 -B "$W/graphics.py" make "$TMP/pictures"
    window "graphics of a window" graphics graphics "$TMP/pictures"
    seen "pictures of graphics" python3 -B "$W/graphics.py" check "$TMP/shot1.png" "$TMP/shot2.png" "$TMP/shot3.png" "$TMP/shot4.png"
    # What a screen reader finds in a window, asked for as another program would. On Linux that needs no
    # bus: the program has one of its own for this.
    "$BIN" build "$W/reader.kr" -o "$TMP/window" >"$TMP/note" 2>&1
    if [ "$SYSTEM" = Darwin ] && KRAIT_UI_PLAY="read;quit" "$TMP/window" 2>/dev/null | grep -q '^read: another Space'; then
        skipped+=("a window for a screen reader (another program is in full screen)")
    else
        window "window for a screen reader" reader reader
    fi
    seen "example with a window" sh -c "cd examples/ui/tasks && '$FULL' test"
    seen "example with several windows" sh -c "cd examples/ui/notes && '$FULL' test"
    seen "example with covers" sh -c "cd examples/ui/covers && '$FULL' test"
fi
unset KRAIT_UI_FONT KRAIT_UI_MONO KRAIT_UI_KEYS

# A window with CSS of Tailwind, and the messages about classes that cannot be used.
total=$((total + 2))
if ! (cd tests/ui/app && "$FULL" run --interp main.kr 2>&1 | cmp -s - expected.txt && "$FULL" run main.kr 2>&1 | cmp -s - expected.txt); then
    echo "FAIL (ui with CSS)"
    fail=$((fail + 1))
fi
said=$(cd tests/ui/app && "$FULL" check wrong.kr 2>&1)
if [ $? -ne 1 ] || [ "$said" != "$(cat tests/ui/app/wrong.txt)" ]; then
    echo "FAIL (messages about CSS)"
    fail=$((fail + 1))
fi

# Random windows and events, against what the script works out.
if command -v cc >/dev/null 2>&1; then
    total=$((total + 1))
    if ! out=$(python3 tests/ui_fuzz.py --runs 30 2>&1); then
        echo "FAIL (ui fuzz)"
        printf '%s\n' "$out" | head -40
        fail=$((fail + 1))
    fi
fi

# Runtime errors must also stop the native program, with the same exit status.
if command -v cc >/dev/null 2>&1; then
    for f in tests/runtime_fail/*.kr; do
        total=$((total + 1))
        "$BIN" build "$f" -o "$TMP/rtf" >/dev/null 2>&1
        ("$TMP/rtf" >/dev/null 2>&1) 2>/dev/null
        code=$?
        if [ "$code" -ne 2 ]; then
            echo "FAIL (native: expected exit 2, got $code): $f"
            fail=$((fail + 1))
        fi
        rm -f "$TMP/rtf"
    done

    # A shared library called from C and from Python, built away from the
    # checkout so that `mod std;` comes from the compiler.
    mkdir -p "$TMP/library"
    cp tests/library/* "$TMP/library"
    total=$((total + 1))
    krait_bin="$PWD/target/release/krait"
    if ! (cd "$TMP/library" && env -u KRAIT_PATH "$krait_bin" build geo.kr --lib) >/dev/null 2>&1; then
        echo "FAIL (library build)"
        fail=$((fail + 1))
    else
        actual=$(cd "$TMP/library" && cc host.c geo.dylib -o host 2>/dev/null || cc host.c ./libgeo.so -o host; cd "$TMP/library" && ./host)
        if [ "$actual" != "$(cat tests/library/host_c.out)" ]; then
            echo "FAIL (library from C)"
            fail=$((fail + 1))
        fi
        total=$((total + 1))
        actual=$(cd "$TMP/library" && python3 -u host.py 2>&1)
        if [ "$actual" != "$(cat tests/library/host_py.out)" ]; then
            echo "FAIL (library from Python)"
            diff <(printf '%s\n' "$actual") tests/library/host_py.out | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    fi
    # Buffers of the caller, from C (with threads) and from Python; and the CSV
    # library against its oracle, from both.
    library() { # name, expected output, command run in the library's folder
        total=$((total + 1))
        actual=$(cd "$TMP/library" && eval "$3" 2>&1)
        local status=$?
        if [ "$status" -ne 0 ] || [ "$actual" != "$2" ]; then
            echo "FAIL (library: $1, exit $status)"
            diff <(printf '%s\n' "$actual") <(printf '%s\n' "$2") | head -20 | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    }
    cp examples/csv/* "$TMP/library"
    built() { if [ -e "$1.dylib" ]; then echo "$1.dylib"; else echo "./lib$1.so"; fi; }
    (cd "$TMP/library" && "$krait_bin" build spans.kr --lib && "$krait_bin" build csvfilter.kr --lib --strict-exports) >/dev/null 2>&1
    library "buffers from C" "$(cat tests/library/spans_c.out)" 'cc spans_host.c "$(built spans)" -lpthread -o spans_host && ./spans_host'
    library "buffers from Python" "$(cat tests/library/spans_py.out)" 'python3 -u spans_host.py'
    # A host finds the library from any folder: by the path in the library on macOS, by
    # the one it was linked with on Linux. Flags can give the library another name.
    library "host in another folder" "$(cat tests/library/host_c.out)" 'lib=geo.dylib; [ -e $lib ] || lib=$PWD/libgeo.so; cc host.c "$lib" -o away && cd / && "$OLDPWD/away"'
    if [ "$(uname)" = Darwin ]; then
        library "name from the flags" "@rpath/named.dylib" '"$krait_bin" build geo.kr --lib -o named --cc-flags "-install_name @rpath/named.dylib" >/dev/null 2>&1 && otool -D named.dylib | tail -n 1'
    fi
    (cd "$TMP/library" && "$krait_bin" build decimal.kr --lib --strict-exports) >/dev/null 2>&1
    library "floats in other locales" done 'cc decimal_host.c "$(built decimal)" -o decimal_host && ./decimal_host'
    library "threads in a library" "$(cat tests/library/crew_c.out)" '"$krait_bin" build crew.kr --lib >/dev/null && cc crew_host.c "$(built crew)" -lpthread -o crew_host && ./crew_host'
    (cd "$TMP/library" && "$krait_bin" build retain.kr --lib) >/dev/null 2>&1
    if [ "$PYTHON_OK" -eq 1 ]; then
        (cd "$TMP/library" && "$krait_bin" build guest.kr --lib) >/dev/null 2>&1
        library "Python in it, from C" "$(cat tests/library/guest_c.out)" 'cc guest_host.c "$(built guest)" -lpthread -o guest_host && ./guest_host'
        library "Python in it, from Python" "$(cat tests/library/guest_py.out)" 'python3 -u guest_host.py'
    fi
    library "failed calls keep no memory" "$(cat tests/library/retain_c.out)" 'cc retain_host.c "$(built retain)" -o rh && ./rh'
    library "strict exports" 1 '"$krait_bin" build spans.kr --lib --strict-exports >/dev/null 2>&1; echo $?'
    library "CSV filter" 0 'python3 -B check.py csvfilter.py --runs 1500 >check.txt || cat check.txt; echo $?'
    printf 'name,city\n"a ""b""",Oslo\nc,Rome\n' > "$TMP/library/p.csv"
    library "CSV filter from C" "$(printf 'kept 1 of 2 rows\nname,city\n"a ""b""",Oslo')" 'cc csvfilter_host.c "$(built csvfilter)" -o cf && ./cf city Oslo < p.csv'
    library "CSV filter has no effects" 0 '"$krait_bin" check csvfilter.kr --lib --allow-effects none >/dev/null; echo $?'
fi

# `krait run` on native code: built once, then reused. It must behave exactly
# like the interpreter, down to the text of runtime errors.
check() { # name, expected, actual
    total=$((total + 1))
    if [ "$2" != "$3" ]; then
        echo "FAIL (cached run: $1)"
        diff <(printf '%s\n' "$2") <(printf '%s\n' "$3") | head -10 | sed 's/^/    /'
        # What a command has said of which `actual` has only the status.
        [ -s "$TMP/note" ] && tail -n 10 "$TMP/note" | cut -c1-600 | sed 's/^/    | /'
        fail=$((fail + 1))
    fi
    mv -f "$TMP/note" "$TMP/said" 2>/dev/null
}
entries() { find "$KRAIT_CACHE" -mindepth 1 -maxdepth 1 2>/dev/null | wc -l | tr -d ' '; }
if command -v cc >/dev/null 2>&1; then
    for f in tests/pass/*.kr; do
        check "$f, first" "$(cat "${f%.kr}.out")" "$("$BIN" run "$f" 2>&1)"
        check "$f, again" "$(cat "${f%.kr}.out")" "$("$BIN" run "$f" 2>&1)"
    done
    for f in tests/runtime_fail/*.kr; do
        # Only the interpreter knows which call used up the stack.
        case "$f" in */stack_overflow*) continue ;; esac
        for j in "" --json; do
            check "$f $j" "$("$BIN" run --interp $j "$f" 2>&1; echo $?)" "$("$BIN" run $j "$f" 2>&1; echo $?)"
        done
    done
    check "stack overflow" "2" "$("$BIN" run tests/runtime_fail/stack_overflow.kr >/dev/null 2>&1; echo $?)"

    KRAIT_CACHE="$TMP/cache2"
    printf 'fn main() -> i64 {\n    println(arg(0), arg(1), stdin_read_all());\n    return 7;\n}\n' > "$TMP/a.kr"
    want="$TMP/a.kr one two
7"
    check "arguments, stdin, status" "$want" "$(printf two | "$BIN" run "$TMP/a.kr" one; echo $?)"
    check "one entry" 1 "$(entries)"
    # A second run must not need the compiler any more.
    printf '#!/bin/sh\necho called >> "%s/cc.log"\nexec cc "$@"\n' "$TMP" > "$TMP/mycc"
    chmod +x "$TMP/mycc"
    printf two | CC="$TMP/mycc" "$BIN" run "$TMP/a.kr" one >/dev/null
    printf two | CC="$TMP/mycc" "$BIN" run "$TMP/a.kr" one >/dev/null
    check "compiler called once" 1 "$(wc -l < "$TMP/cc.log" | tr -d ' ')"
    # An edit, also in a module, is a new program.
    mkdir -p "$TMP/edit"
    printf 'mod m;\nfn main() { println(m::f()); }\n' > "$TMP/edit/main.kr"
    printf 'fn f() -> i64 { return 1; }\n' > "$TMP/edit/m.kr"
    a=$("$BIN" run "$TMP/edit/main.kr" 2>&1)
    printf 'fn f() -> i64 { return 2; }\n' > "$TMP/edit/m.kr"
    check "edited module" "1 2" "$a $("$BIN" run "$TMP/edit/main.kr" 2>&1)"
    # An entry whose source does not match is replaced, not run.
    for d in "$KRAIT_CACHE"/*/; do echo damaged > "$d/program.c"; printf '#!/bin/sh\necho wrong\n' > "$d/program"; done
    check "damaged entry" 2 "$("$BIN" run "$TMP/edit/main.kr" 2>&1)"
    # Many first runs at once.
    KRAIT_CACHE="$TMP/cache3"
    for i in 1 2 3 4 5 6 7 8 9 10; do "$BIN" run "$TMP/edit/main.kr" > "$TMP/race$i" 2>&1 & done
    wait
    check "ten at once" "10" "$(cat "$TMP"/race* | grep -cx 2)"
    check "ten at once, entries" 1 "$(entries)"
    # Large local arrays and deep recursion work as in the interpreter.
    printf 'fn f(n: i64) -> i64 { let a = [n; 60]; if n == 0 { return 0; } return f(n - 1) + a[3] - a[2] + 1; }\nfn main() { let mut a = [0; 2000000]; a[1999999] = f(19000); println(a[1999999]); }\n' > "$TMP/big.kr"
    check "big stack" 19000 "$("$BIN" run "$TMP/big.kr" 2>&1)"
    # --no-check drops contracts only: bounds that a contract proved are back.
    printf 'fn at(a: &[i64; 4], x: i64) -> i64 requires { x >= 0 && x < 4 } { return a[x]; }\nfn main() { let a = [1, 2, 3, 4]; println(at(&a, arg_count() + 8)); }\n' > "$TMP/nc.kr"
    check "--no-check" "$("$BIN" run --interp --no-check "$TMP/nc.kr" 2>&1)" "$("$BIN" run --no-check "$TMP/nc.kr" 2>&1)"
    # Overflow stays an error at every width: without contracts the flag changes nothing.
    for e in '9223372036854775807 + n' '(250 as u8) + (n as u8) + 10' '-((-127 - n) as i8)' '(2147483647 as i32) + (n as i32)' \
        '(n as u64) - (2 as u64)' '(4294967296 as u64) * (4294967296 as u64) * (n as u64)' 'abs(-9223372036854775807 - n)'; do
        printf 'fn main() { let n = arg_count(); println(%s); }\n' "$e" > "$TMP/nc.kr"
        want=$("$BIN" run --interp "$TMP/nc.kr" 2>&1; echo $?)
        check "overflow with --no-check stops: $e" 2 "$(printf '%s\n' "$want" | tail -1)"
        check "overflow with --no-check, interpreter: $e" "$want" "$("$BIN" run --interp --no-check "$TMP/nc.kr" 2>&1; echo $?)"
        check "overflow with --no-check, native: $e" "$want" "$("$BIN" run --no-check "$TMP/nc.kr" 2>&1; echo $?)"
    done
    # `krait build` leaves what lies next to the output alone, and nothing of its own
    # behind, also when the C compiler fails.
    mkdir -p "$TMP/beside"
    cp tests/gpu/threads.kr "$TMP/beside/prog.kr"
    for job in "0:" "0:--gpu fib" "1:--link no_such_library"; do
        for f in prog.c prog.metal.m; do echo mine > "$TMP/beside/$f"; done
        # shellcheck disable=SC2086
        (cd "$TMP/beside" && "$ABS_BIN" build prog.kr ${job#*:}) >/dev/null 2>&1
        code=$?
        check "build leaves its neighbours alone (${job#*:})" "${job%%:*} mine mine prog.c prog.kr prog.metal.m" \
            "$code $(cd "$TMP/beside" && cat prog.c prog.metal.m 2>/dev/null | tr '\n' ' ')$(ls -A "$TMP/beside" | grep -vx prog | tr '\n' ' ' | sed 's/ $//')"
    done
fi
# `krait test`: both backends report the same, except where the stack ran out,
# and one broken test does not touch the next.
for j in "" --json; do
    for f in tests/runner/*.kr; do
        check "test $f $j" \
            "$("$BIN" test --interp $j "$f" 2>&1 | grep -v 'test_deep\|:2:37'; echo "${PIPESTATUS[0]}")" \
            "$("$BIN" test $j "$f" 2>&1 | grep -v 'test_deep\|:2:37'; echo "${PIPESTATUS[0]}")"
    done
done
check "tests after a crash" "test test_after ... ok
8 test(s), 5 failed" "$("$BIN" test tests/runner/crash_test.kr 2>&1 | tail -2)"

# Without a compiler, with a broken one, or with no place for the cache, the
# interpreter takes over and says so.
printf 'fn main() { println(5); }\n' > "$TMP/five.kr"
check "no compiler" "5 1" "$(CC=/nonexistent/cc "$BIN" run "$TMP/five.kr" 2>"$TMP/note") $(grep -c 'note: using the interpreter' "$TMP/note")"
check "broken compiler" "5 1" "$(CC=/usr/bin/false "$BIN" run "$TMP/five.kr" 2>"$TMP/note") $(grep -c 'note: using the interpreter' "$TMP/note")"
if command -v cc >/dev/null 2>&1; then
    check "no cache directory" "5 1" "$(KRAIT_CACHE=/dev/null/x "$BIN" run "$TMP/five.kr" 2>"$TMP/note") $(grep -c 'note: using the interpreter' "$TMP/note")"
fi
printf 'extern fn nowhere_to_be_found(x: i64) -> i64;\nfn main() { println(1); println(nowhere_to_be_found(1)); }\n' > "$TMP/ext.kr"
check "native-only program that does not link" 1 "$(CC=/usr/bin/false "$BIN" run "$TMP/ext.kr" 2>/dev/null; echo $?)"

# What `contracts`, `check` and `audit` report, including the right file for
# modules, nested modules and generic functions.
P=tests/policies
places=$("$BIN" contracts --json $P/main.kr | sed -E 's/.*"file":"([^"]*)","line":([0-9]+).*"fn":"([^"]*)","kind":"([^"]*)".*"role":"([^"]*)".*/\1:\2 \3 \4 \5/')
check "contracts name their file" "$P/main.kr:5 main -> shapes::area::square call obligation
$P/shapes/area.kr:2 shapes::area::square requires assumption
$P/shapes/area.kr:3 shapes::area::square ensures obligation
$P/math.kr:4 math::one ensures obligation
$P/math.kr:8 math::pick<i64> ensures obligation" "$places"
check "no contracts, as JSON" "" "$("$BIN" contracts --json $P/divides.kr)"
check "check --json success" "{\"event\":\"summary\",\"schema\":1,\"file\":\"$P/divides.kr\",\"status\":\"ok\",\"contracts\":{\"proved\":0,\"unproved\":0,\"assumed\":0},\"functions\":0,\"with_ensures\":0}" \
    "$("$BIN" check --require-proved --json $P/divides.kr)"
policy() { # file, flags...: codes with line and function, then the exit code
    local f=$1
    shift
    "$BIN" check "$P/$f" --json "$@" | sed -nE 's/.*"line":([0-9]+).*"code":"([A-Z_]+)".*/\2 \1/p' | tr '\n' ' '
    echo "${PIPESTATUS[0]}"
}
check "no traps: division" "E_UNPROVED_TRAP 1 E_UNPROVED_TRAP 1 1" "$(policy divides.kr --no-traps)"
check "no traps: proved" "0" "$(policy total.kr --no-traps --require-proved --require-contracts --allow-effects print)"
check "no traps: negative numbers" "0" "$(policy negative.kr --no-traps)"
check "no traps: input piece by piece" "0" "$(policy lines.kr --no-traps --allow-effects input,files,print)"
check "missing contracts" "E_MISSING_CONTRACT 3 E_MISSING_CONTRACT 7 1" "$(policy effects.kr --require-contracts)"
check "effects" "E_EFFECT 11 E_EFFECT 3 1" "$(policy effects.kr --allow-effects print)"
check "effects allowed" "0" "$(policy effects.kr --allow-effects print,files,env)"
check "effects of C functions" "E_EFFECT 17 E_EFFECT 5 E_EFFECT 9 1" "$(policy c_calls.kr --allow-effects print)"
check "unknown effect" "2" "$("$BIN" check $P/effects.kr --allow-effects disk 2>/dev/null; echo $?)"
check "preconditions at calls" "bad contract
closure in clos contract
closure in val contract
meth contract
rec stack" "$("$BIN" audit --json $P/requires.kr | sed -nE 's/.*"event":"trap".*"fn":"([^"]*)","kind":"([a-z]*)".*/\1 \2/p' | grep -v overflow | sort)"
if command -v python3 >/dev/null 2>&1; then
    check "audit lists every runtime error" 0 "$(python3 tests/audit_check.py >"$TMP/note" 2>&1; echo $?)"
    check "CommonMark 0.31.2 renderer" 0 "$("$BIN" build examples/commonmark/main.kr -o "$TMP/krait-mark" >"$TMP/note" 2>&1 &&
        python3 -B examples/commonmark/check.py "$TMP/krait-mark" >>"$TMP/note" 2>&1; echo $?)"
    check "nothing left behind by errors" 0 "$(python3 tests/fault_test.py "$BIN" --few --seconds 1 >"$TMP/note" 2>&1; echo $?)"
    grep -q '^skip' "$TMP/said" && skipped+=("what errors leave behind (a C compiler with AddressSanitizer)")
    check "files, stdin and pipes piece by piece" 0 "$(python3 -B tests/stream_test.py "$BIN" >"$TMP/note" 2>&1; echo $?)"
    check "real programs" 0 "$(python3 tests/real_test.py >"$TMP/note" 2>&1; echo $?)"
    check "C library as in the headers" 0 "$(python3 tests/libc_check.py >"$TMP/note" 2>&1; echo $?)"
    check "the first of several errors" 0 "$(python3 -B tests/order_fuzz.py "$BIN" --runs 12 >"$TMP/note" 2>&1; echo $?)"
    check "f32 has the bits Python gets" 0 "$(python3 tests/f32_model.py --runs 12 >"$TMP/note" 2>&1; echo $?)"
    check "floats as text as Python has them" 0 "$(python3 tests/float_model.py --runs 5000 >"$TMP/note" 2>&1; echo $?)"
    check "u64 has the values Python predicts" 0 "$(python3 tests/u64_model.py --runs 12 >"$TMP/note" 2>&1; echo $?)"
    check "claims that must stay open" "$(grep -o 'assert(' tests/proofs_open.kr | wc -l | tr -d ' ') 0" "$("$BIN" contracts tests/proofs_open.kr >"$TMP/note" 2>&1; echo "$(grep -c ' assert .*runtime-checked' "$TMP/note") $(grep -c ' assert .*proved:' "$TMP/note")")"
    check "proofs about random data" 0 "$(python3 tests/data_fuzz.py --runs 60 >"$TMP/note" 2>&1; echo $?)"
    check "proofs of random programs" 0 "$(python3 tests/proof_fuzz.py --runs 120 >"$TMP/note" 2>&1; echo $?)"
    "$BIN" proofs examples/closures.kr -o "$TMP/evidence.json" >/dev/null 2>&1
    check "evidence: verified from the file" 0 "$("$BIN" proofs examples/closures.kr --verify "$TMP/evidence.json" >"$TMP/note" 2>&1; echo $?)"
    check "evidence: adds up without the compiler" 0 "$(python3 tools/check_evidence.py "$TMP/evidence.json" >"$TMP/note" 2>&1; echo $?)"
    # That the `else` never runs is proved, so what is in it is nothing to prove.
    printf 'fn f(x: i64, y: i64) {\n    if x == x { } else { println(y + 2); }\n}\nfn main() { f(1, 2); }\n' > "$TMP/never.kr"
    check "evidence: of code that never runs" 0 "$("$BIN" proofs "$TMP/never.kr" -o "$TMP/never.json" >"$TMP/note" 2>&1 && "$BIN" proofs "$TMP/never.kr" --verify "$TMP/never.json" >"$TMP/note" 2>&1; echo $?)"
    # The limit of `x >> 10` is the largest number that evidence does not have as text.
    printf 'fn f(x: i64) -> i64 { (x >> 10) / 4 }\nfn main() { println(f(5000)); }\n' > "$TMP/limit.kr"
    check "evidence: with a limit just below 2^53" 0 "$("$BIN" proofs "$TMP/limit.kr" -o "$TMP/limit.json" >"$TMP/note" 2>&1 && "$BIN" proofs "$TMP/limit.kr" --verify "$TMP/limit.json" >"$TMP/note" 2>&1; echo $?)"
    check "evidence: of another program is refused" 1 "$("$BIN" proofs examples/threads.kr --verify "$TMP/evidence.json" >"$TMP/note" 2>&1; echo $?)"
    for how in "" --interp; do
        # shellcheck disable=SC2086
        "$BIN" test tests/proofs_must_trap.kr $how >"$TMP/note" 2>&1
        check "programs that must stop do ($how)" "0 same" "$(grep -cE 'wrong proof|\.\.\. ok' "$TMP/note") $(sed -n 's/^\([0-9]*\) test(s), \([0-9]*\) failed$/\1 \2/p' "$TMP/note" | awk '{ print ($1 == $2 && $1 > 20) ? "same" : "different" }')"
    done
    check "threads and shared storage" 0 "$(python3 tests/race_fuzz.py --plain --runs 40 >"$TMP/note" 2>&1; echo $?)"
    check "tasks take the same turns in both backends" 0 "$(python3 tests/task_fuzz.py --runs 80 >"$TMP/note" 2>&1; echo $?)"
    for name in values serial family; do
        "$BIN" run --interp "tests/recursion/$name.kr" >"$TMP/want" 2>&1
        "$BIN" build "tests/recursion/$name.kr" --parallel -o "$TMP/recursion" >"$TMP/note" 2>&1
        for threads in 1 2 8; do
            check "parallel recursion ($name, $threads threads)" same "$(KRAIT_THREADS=$threads "$TMP/recursion" 2>&1 | cmp -s - "$TMP/want" && echo same || echo different)"
        done
    done
    # In an `attempt` a loop uses other threads only if no error can come up in it.
    cat >"$TMP/sure.kr" <<'KR'
mod std;
fn scale(a: &mut [f64; 1000], by: f64) { let mut i = 0; while i < 1000 { a[i] = sqrt(i as f64) * by; i = i + 1; } }
fn count(n: i64) -> i64 { let mut s = 0; let mut i = 0; while i < 1000 { s = s + i * n; i = i + 1; } s }
fn main() {
    let mut a = [0.0; 1000];
    { let r = &mut a; println(std::task::attempt(|| { scale(r, 2.0); }).is_ok()); }
    println(a[4], std::task::attempt(|| -> i64 { count(9000000000000000) }).is_err());
}
KR
    check "threads inside of an attempt" "1 1
true
4.000000 true" "$("$BIN" build "$TMP/sure.kr" --parallel -o "$TMP/sure" --emit-c "$TMP/sure.c" >"$TMP/note" 2>&1
        echo "$(grep -c '= krait_threads(true);' "$TMP/sure.c") $(grep -c '= krait_thread_count();' "$TMP/sure.c")"; KRAIT_THREADS=8 "$TMP/sure" 2>&1)"
    # `metal` falls back to the normal version where there is no GPU.
    for job in programs:trees,span,even,walk,ack,ways,chain,swing,lent,low,high,deep threads:fib stops:grow; do
        name=${job%%:*}
        "$BIN" build "tests/gpu/$name.kr" -o "$TMP/ongpu" >"$TMP/note" 2>&1
        "$TMP/ongpu" >"$TMP/want" 2>&1; echo "exit $?" >>"$TMP/want"
        "$BIN" build "tests/gpu/$name.kr" --gpu "${job#*:}" -o "$TMP/ongpu" >"$TMP/note" 2>&1
        for how in off host metal auto; do
            check "recursion on the GPU ($name, $how)" same "$({ KRAIT_GPU=$how "$TMP/ongpu" 2>&1; echo "exit $?"; } | cmp -s - "$TMP/want" && echo same || echo different)"
        done
    done
    check "random recursion as on the GPU" 0 "$(python3 tests/gpu/fuzz.py "$BIN" 25 3 >"$TMP/note" 2>&1; echo $?)"
    printf 'fn f(x: f64, n: i64) -> i64 { if n == 0 { return 0; } return f(x * 0.5, n - 1); }\nfn g(n: i64) -> i64 { println(n); if n == 0 { return 0; } return g(n - 1); }\nfn main() { println(f(1.0, 3) + g(2)); }\n' >"$TMP/no.kr"
    check "GPU: refuses numbers with a point" 1 "$("$BIN" build "$TMP/no.kr" --gpu f -o "$TMP/no" 2>&1 | grep -c 'takes or returns a `f64`')"
    check "GPU: refuses effects" 1 "$("$BIN" build "$TMP/no.kr" --gpu g -o "$TMP/no" 2>&1 | grep -c 'cannot run on the GPU: it has effects')"
    check "GPU: refuses unknown functions" 1 "$("$BIN" build "$TMP/no.kr" --gpu h -o "$TMP/no" 2>&1 | grep -c 'there is no function `h`')"
    check "random asserts and decreases" 0 "$(python3 tests/assert_fuzz.py "$BIN" 300 3 >"$TMP/note" 2>&1; echo $?)"
    check "random parallel recursion" 0 "$(python3 tests/recursion/fuzz.py "$BIN" 25 3 >"$TMP/note" 2>&1; echo $?)"
    check "facts across assignments" 0 "$(python3 tests/assign_fuzz.py --runs 300 >"$TMP/note" 2>&1; echo $?)"
    check "types and values of literals" 0 "$(python3 tests/literal_fuzz.py --runs 300 --seed 1 >"$TMP/note" 2>&1; echo $?)"
    check "Map against a dict" 0 "$(python3 tests/map_model.py 25 >"$TMP/note" 2>&1; echo $?)"
    check "Recursive enums against tuples" 0 "$(python3 tests/tree_model.py 12 >"$TMP/note" 2>&1; echo $?)"
    check "Vec against a list" 0 "$(python3 tests/vec_model.py --runs 60 >"$TMP/note" 2>&1; echo $?)"
    check "text functions against Python" 0 "$(python3 tests/text_model.py 100 >"$TMP/note" 2>&1; echo $?)"
fi

if [ ${#skipped[@]} -gt 0 ]; then
    echo "not tested on this machine:"
    printf '  %s\n' "${skipped[@]}"
    if [ "${KRAIT_REQUIRE_ALL:-0}" = 1 ]; then
        for s in "${skipped[@]}"; do
            [ -n "${KRAIT_MAY_SKIP:-}" ] && [[ "$s" == "$KRAIT_MAY_SKIP"* ]] && continue
            echo "FAIL (required, but not tested: $s)"
            total=$((total + 1))
            fail=$((fail + 1))
        done
    fi
fi
echo "$((total - fail))/$total tests passed"
[ "$fail" -eq 0 ]
