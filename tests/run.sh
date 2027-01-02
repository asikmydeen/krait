#!/usr/bin/env bash
# Saanru test suite.
#   tests/pass/*.snru          must run and match the .out file next to it
#   tests/fail/*.snru          must be rejected by the compiler (exit 1)
#   tests/runtime_fail/*.snru  must compile but fail at runtime (exit 2)
#   tests/native_fail/*.snru   the same for native code alone, with the .out file next to it
# When a C compiler is available, every program is also rebuilt with the C
# backend and its output must be byte-identical to the interpreter's.
#
#   tests/run.sh                 everything, one case after the other
#   tests/run.sh -j 12           the same, 12 at once
#   tests/run.sh NAME..          cases with one of these in their name: tests/run.sh pass/hello.snru
#   tests/run.sh --part 2/4      the second of four parts, which together are everything
#   tests/run.sh --list          only the names, one in each line; also with NAME or --part
#   tests/run.sh --times FILE    also writes the seconds, the kind and the names of what ran
set -uo pipefail

# How it works. Every process goes through this file from top to bottom, and `on` says for each
# case whether it is one of its own. So a case is written like this, or with `if on ...; then`:
#
#   on "what holds" && check 0 "$(command >"$TMP/note" 2>&1; echo $?)"
#   on "one" "two" && { check "one" 1 "$a"; check "two" 2 "$b"; }     # one needs the other
#
# What is outside of that runs in every process, so it has to be quick and change nothing that
# others see. A case that this machine cannot run calls `leave_out`. What cannot run beside
# others says so before its `on`:
#   LANE=files   it writes files with a fixed name: one of these at a time
#   LANE=time    it measures time, or a thread and a clock race in it: after all others
#   LANE=net     servers with limits in milliseconds: the same
#   LANE=screen  it opens windows: the same
#   LANE=short   nothing of that, for `seen`, which takes the screen otherwise
#   SLOW=1       it takes more than a few seconds: it begins early, and parts share these evenly
LANE=
SLOW=

usage() {
    echo "usage: tests/run.sh [-j N] [--part I/N] [--list] [--times FILE] [NAME..]" >&2
    exit 2
}
jobs=0 part=1 parts=1 list=no times="" worker="" pass="" wanted=() options=()
while [ $# -gt 0 ]; do
    case "$1" in
        -j) jobs=${2:-}; shift ;;
        -j*) jobs=${1#-j} ;;
        --part)
            part=${2:-}
            [[ "$part" =~ ^[1-9][0-9]*/[1-9][0-9]*$ ]] || usage
            options+=("$1" "$2")
            parts=${part#*/} part=${part%/*}
            [ "$part" -le "$parts" ] || usage
            shift ;;
        --list) list=yes ;;
        --times) times=${2:-}; [ -n "$times" ] || usage; shift ;;
        --worker) RUN=$2 worker=$3 pass=$4 times=$2/times; shift 3 ;; # Only for this script itself.
        -*) usage ;;
        *) wanted+=("$1"); options+=("$1") ;;
    esac
    shift
done
[[ "$jobs" =~ ^[0-9]+$ ]] || usage
if [ -n "$times" ] && [ -z "$worker" ]; then
    case "$times" in /*) ;; *) times="$PWD/$times" ;; esac
    : >"$times" || exit 2
fi
[ -n "$worker" ] || cd -P "$(dirname "$0")/.."

BIN=./target/release/saanru
if [ ! -x "$BIN" ]; then
    echo "error: $BIN not found; run: cargo build --release" >&2
    exit 1
fi

fail=0
total=0
index=0
found=0
names=() known="0 0"
turn_slow=0 turn_short=0 turn_files=0 turn_time=0 turn_net=0 turn_screen=0
if [ -n "$worker" ]; then TMP="$RUN/$worker"; mkdir -p "$TMP"; else TMP=$(mktemp -d); fi
trap 'rm -rf "$TMP"' EXIT
export SAANRU_CACHE="$TMP/cache"

on() { # the names of cases that run together
    finish "the case: $1"
    local kind="${LANE:-${SLOW:+slow}}" name like turn mine=no
    kind=${kind:-short}
    LANE= SLOW=
    index=$((index + 1))
    # The cases of each kind are dealt out one by one.
    eval "turn=\$turn_$kind turn_$kind=\$((turn_$kind + 1))"
    [ $((turn % parts + 1)) -eq "$part" ] || return 1
    if [ ${#wanted[@]} -gt 0 ]; then
        for name in "$@"; do
            for like in "${wanted[@]}"; do
                # shellcheck disable=SC2254
                case "$name" in *$like*) mine=yes ;; esac
            done
        done
        [ "$mine" = yes ] || return 1
    fi
    if [ "$list" = yes ]; then
        printf '%s\n' "$@"
        return 1
    fi
    if [ -n "$worker" ]; then
        [ "$kind" = "$pass" ] || return 1
        # Who makes the file has the case.
        set -C
        { : >"$RUN/case.$index"; } 2>/dev/null
        turn=$?
        set +C
        [ "$turn" -eq 0 ] || return 1
        printf '%s\n' "$@" >>"$RUN/ran"
        printf '  %s\n' "$@" >"$RUN/now.$worker"
        exec 3>&1 4>&2 >"$RUN/said.$worker" 2>&1
    fi
    names=("$@")
    case_kind=$kind case_began=$SECONDS case_failed=$fail case_count=$#
    found=$((found + $#))
    total=$((total + $#))
}
# Ends the case that is open. A worker says what it found in one piece.
finish() { # what comes next
    if [ ${#names[@]} -eq 0 ]; then
        [ "$total $fail" = "$known" ] || no_on "what comes before ${1:-the end}"
        return 0
    fi
    if [ -n "$worker" ]; then
        exec >&3 2>&4 3>&- 4>&-
        # Without this, a check that this script does not have, or not yet, would count as passed.
        if grep -qE '^tests/run\.sh: line [0-9]+: .*: command not found$' "$RUN/said.$worker"; then
            echo "FAIL (tests/run.sh has no such command: ${names[0]})" >>"$RUN/said.$worker"
            fail=$((fail + 1))
        fi
        if [ -s "$RUN/said.$worker" ]; then
            until mkdir "$RUN/saying" 2>/dev/null; do sleep 0.1; done
            cat "$RUN/said.$worker"
            rmdir "$RUN/saying"
        fi
        printf '%s %s\n' "$case_count" $((fail - case_failed)) >>"$RUN/results"
        : >"$RUN/now.$worker"
    fi
    if [ -n "${times:-}" ]; then
        local IFS=';'
        printf '%s\t%s\t%s\n' $((SECONDS - case_began)) "$case_kind" "${names[*]}" >>"$times"
    fi
    names=() known="$total $fail"
}
# A test that is not behind an `on` would run in every process, and nobody would hear of its failure.
no_on() {
    echo "error: tests/run.sh: there is no \`on\` for $1" >&2
    exit 2
}
# Whether the open case has this name.
open_is() {
    local name
    [ ${#names[@]} -gt 0 ] || return 1
    for name in "${names[@]}"; do [ "$name" = "$1" ] && return 0; done
    return 1
}
check() { # name if several cases are open, expected, actual
    [ $# -eq 3 ] || set -- "${names[0]:-}" "$@"
    open_is "$1" || no_on "the check: $1"
    if [ "$2" != "$3" ]; then
        echo "FAIL (cached run: $1)"
        diff <(printf '%s\n' "$2") <(printf '%s\n' "$3") | head -10 | sed 's/^/    /'
        # What a command has said of which `actual` has only the status.
        [ -s "$TMP/note" ] && tail -n 10 "$TMP/note" | cut -c1-600 | sed 's/^/    | /'
        fail=$((fail + 1))
    fi
    mv -f "$TMP/note" "$TMP/said" 2>/dev/null
}
# What this machine cannot test. It is listed at the end, and with
# SAANRU_REQUIRE_ALL=1 (as in CI) it is a failure, except what starts with
# SAANRU_MAY_SKIP.
skipped=()
skip() {
    local s
    [ "$list" = no ] || return 0
    if [ ${#skipped[@]} -gt 0 ]; then
        for s in "${skipped[@]}"; do [ "$s" != "$1" ] || return 0; done
    fi
    skipped+=("$1")
    [ -z "$worker" ] || printf '%s\t%s\n' "$index" "$1" >>"$RUN/skipped"
}
leave_out() { # why
    skip "$1"
    total=$((total - case_count))
    case_count=0
}
report() {
    if [ "$found" -eq 0 ] && [ ${#wanted[@]} -gt 0 ]; then
        echo "error: no case has this in its name: ${wanted[*]}" >&2
        exit 1
    fi
    if [ ${#skipped[@]} -gt 0 ]; then
        echo "not tested on this machine:"
        printf '  %s\n' "${skipped[@]}"
        if [ "${SAANRU_REQUIRE_ALL:-0}" = 1 ]; then
            for s in "${skipped[@]}"; do
                [ -n "${SAANRU_MAY_SKIP:-}" ] && [[ "$s" == "$SAANRU_MAY_SKIP"* ]] && continue
                echo "FAIL (required, but not tested: $s)"
                total=$((total + 1))
                fail=$((fail + 1))
            done
        fi
    fi
    echo "$((total - fail))/$total tests passed"
    [ "$fail" -eq 0 ]
    exit
}

if [ "$jobs" -gt 0 ] && [ "$list" = no ]; then
    RUN=$TMP
    pids=()
    again() { "$BASH" tests/run.sh "$@" ${options[@]+"${options[@]}"} </dev/null; }
    # Each is a group of processes, so that all it started can be stopped with it.
    start() {
        set -m
        "$@" &
        pids+=($!)
        set +m
    }
    both() { again --worker "$RUN" "$1" slow; again --worker "$RUN" "$1" short; }
    all_done() {
        wait "${pids[@]}"
        pids=()
    }
    stopped() {
        trap '' INT TERM
        echo "stopped; these were running:"
        cat "$RUN"/now.*
        for pid in ${pids[@]+"${pids[@]}"}; do kill -TERM -- "-$pid" 2>/dev/null; done
        exit 130
    }
    trap stopped INT TERM
    again --list >"$RUN/names"
    : >"$RUN/ran"
    : >"$RUN/results"
    : >"$RUN/skipped"
    : >"$RUN/times"
    for k in $(seq "$jobs"); do start both "$k"; done
    start again --worker "$RUN" files files
    all_done
    for lane in time net screen; do start again --worker "$RUN" "$lane" "$lane"; done
    all_done
    while read -r count failed; do
        total=$((total + count))
        fail=$((fail + failed))
    done <"$RUN/results"
    [ -z "$times" ] || cp "$RUN/times" "$times"
    # A case that ended its process has no result.
    LC_ALL=C sort "$RUN/names" >"$RUN/names.sorted"
    LC_ALL=C sort "$RUN/ran" | LC_ALL=C comm -3 "$RUN/names.sorted" - | tr -d '\t' >"$RUN/lost"
    cat "$RUN"/now.* 2>/dev/null | sed 's/^  //' >>"$RUN/lost"
    while IFS= read -r name; do
        echo "FAIL (it did not run to its end): $name"
        total=$((total + 1))
        fail=$((fail + 1))
    done <"$RUN/lost"
    while IFS=$'\t' read -r index name; do skip "$name"; done < <(sort -n "$RUN/skipped")
    found=$(wc -l <"$RUN/names")
    report
fi

command -v cc >/dev/null 2>&1 || skip "C backend (cc)"
command -v python3 >/dev/null 2>&1 || skip "python3"

# Programs in which a thread, or another language, races with what sleeps, and those that write
# files with fixed names. They are found by what is in them, so new ones are too.
PROGRAMS="tests/pass/*.snru tests/native/*.snru tests/native_fail/*.snru tests/runtime_fail/*.snru tests/runner/*.snru examples/*.snru"
# shellcheck disable=SC2086
RACES=" $(grep -lE 'sleep|_ms\(' $PROGRAMS | xargs grep -lE 'spawn\(|extern (python|js|rust)|monotonic_ms|PIPE' | tr '\n' ' ')"
# shellcheck disable=SC2086
FIXED=" $(grep -lE '"/tmp/saanru_' $PROGRAMS | tr '\n' ' ')"
lane_of() { # a program: sets the lane of the next `on`
    case "$RACES" in *" $1 "*) LANE=time; return ;; esac
    case "$FIXED" in *" $1 "*) LANE=files ;; *) LANE= ;; esac
}

for f in tests/pass/*.snru; do
    lane_of "$f"
    on "$f, interpreted" || continue
    expected="${f%.snru}.out"
    actual=$("$BIN" run --interp "$f" 2>&1)
    if [ "$actual" != "$(cat "$expected")" ]; then
        echo "FAIL (wrong output): $f"
        diff <(printf '%s\n' "$actual") "$expected" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
done

for f in tests/fail/*.snru; do
    lane_of "$f"
    on "$f, refused" || continue
    if "$BIN" run --interp "$f" >/dev/null 2>&1; then
        echo "FAIL (compiled but should not): $f"
        fail=$((fail + 1))
    fi
done

# The code of each of these, which agents and tools go by. Locales sort `_` differently.
if SLOW=1 on "the codes of tests/fail"; then
    codes=$(for f in tests/fail/*.snru; do
        echo "$(basename "$f" .snru) $("$BIN" check --json "$f" 2>/dev/null | sed -n 's/.*"code":"\(E_[A-Z_]*\)".*/\1/p' | sort -u | tr '\n' ' ' | sed 's/ $//')"
    done | sed 's/ $//' | LC_ALL=C sort)
    if ! diff <(printf '%s\n' "$codes") tests/fail/codes.txt >"$TMP/note"; then
        echo "FAIL (diagnostic codes changed; tests/fail/codes.txt has the expected ones)"
        head -20 "$TMP/note" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

for f in tests/runtime_fail/*.snru; do
    lane_of "$f"
    on "$f, stopped by the interpreter" || continue
    "$BIN" run --interp "$f" >/dev/null 2>&1
    code=$?
    if [ "$code" -ne 2 ]; then
        echo "FAIL (expected runtime failure, exit 2, got $code): $f"
        fail=$((fail + 1))
    fi
done

# A `main` that returns a `Result`: an `Err` goes to stderr with exit status 1,
# an integer in `Ok` is the exit status. Both backends agree.
if on "main returning a Result"; then
    main_result_ok=1
    for arg in "7" "x" ""; do
        case "$arg" in
            7) want_code=7; want_err="" ;;
            x) want_code=1; want_err="error: bad number x" ;;
            *) want_code=1; want_err="error: no argument" ;;
        esac
        for mode in "" "--interp"; do
            err=$("$BIN" run $mode tests/main/main_result.snru ${arg:+"$arg"} 2>&1 >"$TMP/main_result.out")
            code=$?
            if [ "$code" -ne "$want_code" ] || [ "$err" != "$want_err" ] || [ "$(cat "$TMP/main_result.out")" != "start" ]; then
                echo "FAIL (main returning a Result, argument '$arg' $mode): exit $code, $err"
                main_result_ok=0
            fi
        done
    done
    [ "$main_result_ok" -eq 1 ] || fail=$((fail + 1))
fi

# Multi-file modules: interpreter output matches the recorded file, and the C
# backend agrees with the interpreter.
if [ -f tests/modules/main.snru ]; then
    if on "modules"; then
        actual=$("$BIN" run --interp tests/modules/main.snru 2>&1)
        if [ "$actual" != "$(cat tests/modules/expected.out)" ]; then
            echo "FAIL (modules output)"
            diff <(printf '%s\n' "$actual") tests/modules/expected.out | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    fi
fi

# SAANRU_PATH: module roots outside the project directory.
ABS_BIN="$PWD/target/release/saanru"
ROOT_DIR="$PWD"
if on "SAANRU_PATH"; then
    printf 'mod std;\n\nfn main() {\n    let parts = str_from("a,b,c").split(",");\n    println(parts.len());\n}\n' > "$TMP/path_prog.snru"
    out=$(cd "$TMP" && SAANRU_PATH="$ROOT_DIR" "$ABS_BIN" run --interp path_prog.snru 2>&1)
    if [ "$out" != "3" ]; then
        echo "FAIL (SAANRU_PATH): $out"
        fail=$((fail + 1))
    fi
fi

# [link] libraries from saanru.toml are passed to the C compiler.
if on "manifest [link] libraries"; then
    mkdir -p "$TMP/linkpkg/src"
    printf '[package]\nname = "linkpkg"\nversion = "0.1.0"\nentry = "src/main.snru"\n\n[link]\nlibs = "m"\n' > "$TMP/linkpkg/saanru.toml"
    printf 'extern fn tgamma(x: f64) -> f64;\n\nfn main() {\n    println(tgamma(5.0));\n}\n' > "$TMP/linkpkg/src/main.snru"
    if "$BIN" build "$TMP/linkpkg/src/main.snru" -o "$TMP/linkpkg/lp" >/dev/null 2>&1 && [ "$("$TMP/linkpkg/lp")" = "24.000000" ]; then
        :
    else
        echo "FAIL (manifest [link] libraries)"
        fail=$((fail + 1))
    fi
fi

# Path dependencies from saanru.toml, on both backends.
if [ -f tests/packages/app/src/main.snru ]; then
    if on "path dependency, interpreter"; then
        actual=$("$BIN" run --interp tests/packages/app/src/main.snru 2>&1)
        if [ "$actual" != "21" ]; then
            echo "FAIL (path dependency, interpreter): $actual"
            fail=$((fail + 1))
        fi
    fi
    if on "path dependency, native"; then
        if "$BIN" build tests/packages/app/src/main.snru -o "$TMP/pkg_app" >/dev/null 2>&1 && [ "$("$TMP/pkg_app" 2>&1)" = "21" ]; then
            :
        else
            echo "FAIL (path dependency, native)"
            fail=$((fail + 1))
        fi
    fi
fi

# Differential testing: the C backend must agree with the interpreter.
if command -v cc >/dev/null 2>&1; then
    for f in tests/pass/*.snru; do
        lane_of "$f"
        on "$f, native" || continue
        name=$(basename "$f" .snru)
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
    # `saanru run` compiles the C of a large program in parts. These are small, so it is told to.
    for f in tests/pass/*.snru; do
        lane_of "$f"
        on "$f, in parts" || continue
        if ! said=$(SAANRU_PARTS=all "$BIN" run "$f" 2>&1) || [ "$said" != "$(cat "${f%.snru}.out")" ]; then
            echo "FAIL (another program in parts): $f"
            diff <(printf '%s\n' "$said") "${f%.snru}.out" | head -20 | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    done
    if command -v python3 >/dev/null 2>&1 && SLOW=1 on "parts: what an edit compiles, and one home for each variable"; then
        if ! python3 -B tests/parts_test.py "$BIN" >"$TMP/note" 2>&1; then
            echo "FAIL (the C of a program in parts)"
            sed 's/^/    /' "$TMP/note"
            fail=$((fail + 1))
        fi
    fi
    # The parallel build must also agree with the interpreter. Memoized
    # functions run no tasks, so there is a build without that as well.
    for f in tests/pass/*.snru; do
        # One after the other, because some of them write files.
        lane_of "$f"
        on "$f, parallel" "$f, memoized and parallel" || continue
        interp=$("$BIN" run --interp "$f" 2>&1)
        native="there is no program"
        "$BIN" build "$f" -o "$TMP/tasks" --parallel >/dev/null 2>&1 && native=$("$TMP/tasks" 2>&1)
        if [ "$interp" != "$native" ]; then
            echo "FAIL (parallel build without memoization disagrees): $f"
            diff <(printf '%s\n' "$interp") <(printf '%s\n' "$native") | sed 's/^/    /'
            fail=$((fail + 1))
        fi
        name="par_$(basename "$f" .snru)"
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
    for f in tests/runtime_fail/*.snru; do
        lane_of "$f"
        on "$f, stopped in native code" || continue
        name=$(basename "$f" .snru)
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
# tests/native/rustlib.snru can link against it.
rustlib_built() {
    command -v cargo >/dev/null 2>&1 &&
        cargo build --release --quiet --manifest-path examples/rustlib/Cargo.toml >/dev/null 2>&1 &&
        [ -f examples/rustlib/target/release/libsaanru_rustlib.a ]
}

. tests/languages.sh
[ "$PYTHON_OK" -eq 1 ] || skip "Python in a program (a shared libpython of version 3.9 or newer)"
[ "$NODE_OK" -eq 1 ] || skip "JavaScript in a program (Node.js 20.12 or newer)"

# Each package is a local fixture, so these cover install and restore offline.
if command -v python3 >/dev/null 2>&1 && command -v cc >/dev/null 2>&1; then
    for manager in pypi npm rust; do
        case "$manager" in
            pypi)
                [ "$PYTHON_OK" -eq 1 ] || continue ;;
            npm)
                [ "$NODE_OK" -eq 1 ] || continue
                if ! command -v npm >/dev/null 2>&1; then
                    skip "npm packages (npm)"
                    continue
                fi ;;
            rust)
                if ! command -v cargo >/dev/null 2>&1; then
                    skip "Cargo packages (cargo)"
                    continue
                fi ;;
        esac
        SLOW=1 on "install and call $manager packages" || continue
        if [ "$manager" = pypi ] && ! python3 -c 'import ensurepip, venv' 2>/dev/null; then
            leave_out "PyPI packages (venv)"
        elif ! python3 -B "tests/${manager}_packages.py" "$BIN" >"$TMP/packages.log" 2>&1; then
            echo "FAIL (install and call $manager packages)"
            cat "$TMP/packages.log"
            fail=$((fail + 1))
        fi
    done
fi

# Native-only programs (e.g. real C libraries with opaque handles): built and
# run with the C backend, compared against a recorded .out file, and the
# interpreter must reject them cleanly.
for f in tests/native/*.snru; do
    [ -e "$f" ] || continue
    name=${f##*/}
    name=${name%.snru}
    has_languages "$name" || continue
    lane_of "$f"
    on "$f, native" "$f, refused by the interpreter" || continue
    if [ "$name" = rustlib ] && ! rustlib_built; then
        leave_out "Rust static library (cargo)"
        continue
    fi
    links=$(sed -n 's|^// link: *||p' "$f" | tr '\n' ' ')
    ccflags=$(cc_flags_of "$f")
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
    expected="${f%.snru}.out"
    actual=$("$TMP/$name" 2>&1)
    if [ "$actual" != "$(cat "$expected")" ]; then
        echo "FAIL (native output): $f"
        diff <(printf '%s\n' "$actual") "$expected" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
    "$BIN" run --interp "$f" >/dev/null 2>&1
    code=$?
    if [ "$code" -ne 2 ]; then
        echo "FAIL (interpreter should reject native-only program with exit 2, got $code): $f"
        fail=$((fail + 1))
    fi
done

# Programs that native code stops with an error that the interpreter has not, such as an
# exception of another language. The messages of JavaScript have whole paths.
for f in tests/native_fail/*.snru; do
    has_languages "${f##*/}" || continue
    lane_of "$f"
    on "$f, stopped with its message" || continue
    actual=$("$BIN" build "$f" -o "$TMP/stops" --cc-flags "$(cc_flags_of "$f")" 2>&1 >/dev/null && "$TMP/stops" 2>&1)
    code=$?
    if [ "$code" -ne 2 ] || [ "${actual//$PWD\//}" != "$(cat "${f%.snru}.out")" ]; then
        echo "FAIL (native, expected a runtime failure, exit 2, got $code): $f"
        diff <(printf '%s\n' "${actual//$PWD\//}") "${f%.snru}.out" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
done

# Watch daemon: re-checks a file after it changes and reports its latency.
if LANE=time on "watch daemon"; then
    printf 'fn main() {\n    println(1);\n}\n' > "$TMP/w.snru"
    "$BIN" check --watch --max-checks 2 "$TMP/w.snru" >/dev/null 2>"$TMP/w.log" &
    WPID=$!
    sleep 0.3
    printf 'fn main() {\n    println(2);\n}\n' > "$TMP/w.snru"
    if wait "$WPID" && grep -q "edit-to-diagnostic" "$TMP/w.log"; then
        :
    else
        echo "FAIL (watch daemon)"
        sed 's/^/    /' "$TMP/w.log"
        fail=$((fail + 1))
    fi
fi

# ... and says the same as a check without --watch.
if LANE=time on "watch: the same as check"; then
    if ! python3 tests/watch_test.py "$BIN" >"$TMP/w.log" 2>&1; then
        echo "FAIL (watch: not the same as check)"
        sed 's/^/    /' "$TMP/w.log"
        fail=$((fail + 1))
    fi
fi

if SLOW=1 on "incremental and fresh declaration checks"; then
    if ! python3 -B tests/incremental_test.py "$BIN" >"$TMP/w.log" 2>&1; then
        echo "FAIL (incremental and fresh declaration checks)"
        sed 's/^/    /' "$TMP/w.log"
        fail=$((fail + 1))
    fi
fi

# Unknown flags, missing values, arguments of the program, and what `run` says when
# it interprets.
if SLOW=1 on "command line"; then
    if ! python3 -B tests/cli_test.py "$BIN" >"$TMP/w.log" 2>&1; then
        echo "FAIL (command line)"
        sed 's/^/    /' "$TMP/w.log"
        fail=$((fail + 1))
    fi
fi

# What users install of a program: where its files and libraries are, and what the system is told.
if SLOW=1 on "bundles"; then
    if ! python3 -B tests/bundle_test.py "$BIN" >"$TMP/w.log" 2>&1; then
        echo "FAIL (bundles)"
        sed 's/^/    /' "$TMP/w.log"
        fail=$((fail + 1))
    fi
fi

# Programs that are linked with more than their own C are built again when one of the files changes, and only then.
if command -v cc >/dev/null 2>&1 && SLOW=1 on "linked programs"; then
    if ! python3 -B tests/link_fuzz.py "$BIN" --runs 40 >"$TMP/w.log" 2>&1; then
        echo "FAIL (linked programs)"
        sed 's/^/    /' "$TMP/w.log"
        fail=$((fail + 1))
    fi
fi

# Workspace member operations, toolchain constraints and package effect ceilings.
if SLOW=1 on "workspace packages and effects"; then
    if ! python3 -B tests/workspace_test.py "$BIN" >"$TMP/w.log" 2>&1; then
        echo "FAIL (workspace packages and effects)"
        sed 's/^/    /' "$TMP/w.log"
        fail=$((fail + 1))
    fi
fi

# Compare certificates with the exact guard identities in emitted C.
if SLOW=1 on "lowered guard evidence"; then
    if ! python3 -B tests/lowering_test.py "$BIN" >"$TMP/w.log" 2>&1; then
        echo "FAIL (lowered guard evidence)"
        sed 's/^/    /' "$TMP/w.log"
        fail=$((fail + 1))
    fi
fi

# Packages: registries in folders and in git repositories, versions, the lock, publishing.
# It needs no network.
if SLOW=1 on "packages"; then
    if ! command -v git >/dev/null 2>&1; then
        skip "packages (git)"
    elif ! python3 -B tests/registry_test.py "$BIN" >"$TMP/w.log" 2>&1; then
        echo "FAIL (packages)"
        sed 's/^/    /' "$TMP/w.log"
        fail=$((fail + 1))
    fi
fi

# What a wrong name, a template in `println` and uses that disagree are answered with.
if SLOW=1 on "names"; then
    if ! python3 -B tests/names_test.py "$BIN" >"$TMP/w.log" 2>&1; then
        echo "FAIL (names)"
        sed 's/^/    /' "$TMP/w.log"
        fail=$((fail + 1))
    fi
fi

# Sockets, TLS, the web server and its clients, against those of Python. What reads the
# requests of strangers has to be proved to stop with an error for none of them.
if on "the request reader is proved"; then
    if ! "$BIN" check std/wire.snru --lib --no-traps --require-proved --allow-effects none >"$TMP/w.log" 2>&1; then
        echo "FAIL (the request reader is not proved)"
        sed 's/^/    /' "$TMP/w.log" | head -20
        fail=$((fail + 1))
    fi
fi
if command -v cc >/dev/null 2>&1; then
    if SLOW=1 on "connect candidates, deadline and cleanup"; then
        if ! python3 -B tests/net/connect_candidates.py "$BIN" >"$TMP/w.log" 2>&1; then
            echo "FAIL (connect candidates, deadline and cleanup)"
            sed 's/^/    /' "$TMP/w.log"
            fail=$((fail + 1))
        fi
    fi
    if LANE=net on "network"; then
        if ! python3 -B tests/net_test.py --short >"$TMP/w.log" 2>&1; then
            echo "FAIL (network)"
            sed 's/^/    /' "$TMP/w.log" | head -60
            fail=$((fail + 1))
        fi
    fi
    command -v openssl >/dev/null 2>&1 || skip "TLS (the openssl program)"
fi

# The guide's complete programs must still compile.
if command -v python3 >/dev/null 2>&1 && [ -f tests/guide_check.py ]; then
    if SLOW=1 on "guide snippets"; then
        if ! python3 tests/guide_check.py >/dev/null 2>&1; then
            echo "FAIL (guide snippets)"
            python3 tests/guide_check.py 2>&1 | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    fi
fi

# Random-program differential testing: the interpreter and the C backend must
# agree on generated programs. A short run in the suite; longer ones are
# `python3 tests/fuzz.py --runs 200`.
if command -v python3 >/dev/null 2>&1 && [ -f tests/fuzz.py ]; then
    if SLOW=1 on "fuzz: both backends agree"; then
        if ! python3 tests/fuzz.py --runs 8 --seed 7 >/dev/null 2>&1; then
            echo "FAIL (fuzz: backends disagree)"
            python3 tests/fuzz.py --runs 8 --seed 7 2>&1 | sed 's/^/    /' | head -20
            fail=$((fail + 1))
        fi
    fi
fi

# stdin_read_all with piped input, on both backends.
if on "stdin_read_all"; then
    printf 'fn main() {\n    let input = stdin_read_all();\n    println(str_len(input));\n}\n' > "$TMP/stdin.snru"
    a=$(printf 'hello world' | "$BIN" run --interp "$TMP/stdin.snru" 2>&1)
    "$BIN" build "$TMP/stdin.snru" -o "$TMP/stdin_bin" >/dev/null 2>&1
    b=$(printf 'hello world' | "$TMP/stdin_bin" 2>&1)
    if [ "$a" != "11" ] || [ "$b" != "11" ]; then
        echo "FAIL (stdin_read_all: interpreter $a, native $b)"
        fail=$((fail + 1))
    fi
fi

# A line of any length, the last one without its end, and what is after it.
if on "read_line, interpreted" "read_line, native"; then
    printf 'fn main() {\n    let s = read_line();\n    println(s.len(), read_line(), read_line(), "[", read_line(), "]");\n}\n' > "$TMP/line.snru"
    awk 'BEGIN { for (i = 0; i < 3000; i++) printf "abcde"; printf "\n\nlast" }' > "$TMP/lines"
    "$BIN" build "$TMP/line.snru" -o "$TMP/line_bin" >/dev/null 2>&1
    for how in "$BIN run --interp $TMP/line.snru" "$TMP/line_bin"; do
        a=$($how < "$TMP/lines" 2>&1)
        if [ "$a" != "15000  last [  ]" ]; then
            echo "FAIL (read_line: $how gives $a)"
            fail=$((fail + 1))
        fi
    done
fi

# Test runner: test_* functions run, pass and fail with the right statuses.
if on "saanru test pass file"; then
    out=$("$BIN" test tests/runner/pass_test.snru 2>&1)
    code=$?
    if [ "$code" -ne 0 ] || ! printf '%s' "$out" | grep -q "3 test(s), 0 failed"; then
        echo "FAIL (saanru test pass file)"
        printf '%s\n' "$out" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi
if on "saanru test fail file"; then
    out=$("$BIN" test tests/runner/fail_test.snru 2>&1)
    code=$?
    if [ "$code" -ne 1 ] || ! printf '%s' "$out" | grep -q "3 test(s), 2 failed"; then
        echo "FAIL (saanru test fail file)"
        printf '%s\n' "$out" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi
if command -v python3 >/dev/null 2>&1; then
    if on "saanru test --json"; then
        "$BIN" test --json tests/runner/pass_test.snru 2>/dev/null | python3 -c '
import json, sys
lines = [json.loads(l) for l in sys.stdin if l.strip()]
assert any(x.get("status") == "ok" for x in lines), lines
assert lines[-1] == {"tests": 3, "failed": 0}, lines[-1]
' || {
            echo "FAIL (saanru test --json)"
            fail=$((fail + 1))
        }
    fi
fi

# Exit status parity: main's integer return value is the process exit code,
# in both the interpreter and a native build.
if on "exit status"; then
    printf 'fn main() -> i64 {\n    return 3;\n}\n' > "$TMP/exit3.snru"
    "$BIN" run --interp "$TMP/exit3.snru" >/dev/null 2>&1
    icode=$?
    "$BIN" build "$TMP/exit3.snru" -o "$TMP/exit3" >/dev/null 2>&1
    "$TMP/exit3" >/dev/null 2>&1
    ncode=$?
    if [ "$icode" -ne 3 ] || [ "$ncode" -ne 3 ]; then
        echo "FAIL (exit status: interpreter $icode, native $ncode, expected 3)"
        fail=$((fail + 1))
    fi
fi

# Prover soundness fuzzing: random functions with contracts. Any clause that
# `saanru contracts` reports as proved must not be violated at run time.
if command -v python3 >/dev/null 2>&1 && [ -f tests/prove_fuzz.py ]; then
    if SLOW=1 on "prove_fuzz: a proved clause holds"; then
        if ! python3 tests/prove_fuzz.py --runs 12 --seed 3 >/dev/null 2>&1; then
            echo "FAIL (prove_fuzz: a proved clause was violated)"
            python3 tests/prove_fuzz.py --runs 12 --seed 3 2>&1 | sed 's/^/    /' | head -30
            fail=$((fail + 1))
        fi
    fi
fi

# The formatter must be idempotent and must not change program behaviour.
for f in tests/pass/*.snru examples/*.snru; do
    [ -e "$f" ] || continue
    lane_of "$f"
    on "$f, formatted" || continue
    cp "$f" "$TMP/fmt_a.snru"
    "$BIN" fmt --write "$TMP/fmt_a.snru" >/dev/null 2>&1
    "$BIN" fmt "$TMP/fmt_a.snru" > "$TMP/fmt_b.snru" 2>&1
    if ! diff -q "$TMP/fmt_a.snru" "$TMP/fmt_b.snru" >/dev/null; then
        echo "FAIL (fmt not idempotent): $f"
        fail=$((fail + 1))
        continue
    fi
    before=$("$BIN" run --interp "$f" 2>&1 </dev/null)
    after=$("$BIN" run --interp "$TMP/fmt_a.snru" 2>&1 </dev/null)
    # An error that the program prints may name its file.
    copy="$TMP/fmt_a.snru"
    after=${after//$copy/$f}
    if [ "$before" != "$after" ]; then
        echo "FAIL (fmt changed behaviour): $f"
        diff <(printf '%s\n' "$before") <(printf '%s\n' "$after") | sed 's/^/    /'
        fail=$((fail + 1))
    fi
done

# The same for files that need C, a host or another file: `fmt` compares the
# program it wrote with the one it read, and fails if they differ.
if SLOW=1 on "fmt keeps every program"; then
    bad=""
    while IFS= read -r f; do
        "$BIN" fmt "$f" > "$TMP/fmt_a.snru" 2>/dev/null && "$BIN" fmt "$TMP/fmt_a.snru" 2>/dev/null |
            cmp -s - "$TMP/fmt_a.snru" || bad="$bad $f"
    done < <(find std examples tests benchmarks -name '*.snru' -not -path 'tests/fail/*')
    for f in tests/fmt/*.out; do
        "$BIN" fmt "${f%.out}.snru" | diff - "$f" || bad="$bad $f"
    done
    if [ -n "$bad" ]; then
        echo "FAIL (fmt changes the program):$bad"
        fail=$((fail + 1))
    fi
fi

# Lines, blank lines and comments are the author's: code that is in order stays as it is.
if SLOW=1 on "fmt keeps the layout"; then
    bad=""
    for f in tests/fmt/layout.snru tests/fmt/languages.snru std/*.snru std/*/*.snru examples/*.snru examples/*/*.snru benchmarks/real/*.snru benchmarks/web/*.snru; do
        "$BIN" fmt "$f" | cmp -s - "$f" || bad="$bad $f"
    done
    if [ -n "$bad" ]; then
        echo "FAIL (fmt moves something in:$bad)"
        fail=$((fail + 1))
    fi
fi

# The binary alone, in an empty folder.
if SLOW=1 on "outside of the repository"; then
    if ! sh tests/try.sh "$BIN" >"$TMP/note" 2>&1; then
        echo "FAIL (outside of the repository)"
        sed 's/^/    /' "$TMP/note"
        fail=$((fail + 1))
    fi
fi

# Loop invariants: the ensures of tests/pass/loop_invariants.snru is proved only
# with the invariants, and a false contract after a loop must NOT be proved.
if on "loop invariant proving"; then
    with_inv=$("$BIN" contracts tests/pass/loop_invariants.snru 2>&1 | grep -c 'ensures      result >= 0  \[proved: interval\]')
    without_inv=$(sed 's/invariant { i >= 0 }//; s/invariant { total >= 0 }//' tests/pass/loop_invariants.snru > "$TMP/noinv.snru"; "$BIN" contracts "$TMP/noinv.snru" 2>&1 | grep -c 'ensures      result >= 0  \[proved: interval\]')
    false_proved=$("$BIN" contracts tests/fail/invariant_unsound.snru 2>&1 | grep -c 'ensures      result == 0  \[proved')
    if [ "$with_inv" -ne 1 ] || [ "$without_inv" -ne 0 ] || [ "$false_proved" -ne 0 ]; then
        echo "FAIL (loop invariant proving: with=$with_inv without=$without_inv false_proved=$false_proved)"
        fail=$((fail + 1))
    fi
fi
for f in tests/fail/invariant_entry.snru tests/fail/invariant_preserve.snru; do
    on "$f, its invariant" || continue
    if "$BIN" run --interp "$f" >/dev/null 2>&1; then
        echo "FAIL (invariant should be rejected): $f"
        fail=$((fail + 1))
    fi
done

# Proof explanations: the report says which rule discharged each clause, and
# --json is machine-readable.
if on "proof explanations"; then
    expl=$("$BIN" contracts tests/pass/features.snru 2>&1)
    if ! printf '%s' "$expl" | grep -q 'requires     true  \[proved: constant\]' ||
        ! printf '%s' "$expl" | grep -q 'ensures      result >= 0  \[proved: interval\]'; then
        echo "FAIL (proof explanations)"
        printf '%s\n' "$expl" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi
if command -v python3 >/dev/null 2>&1; then
    if on "contracts --json"; then
        "$BIN" contracts --json tests/pass/linear_contracts.snru 2>/dev/null | python3 -c '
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
fi

# Linear/SMT-based bounds and overflow elimination: with compound linear
# assumptions the generated C has no bounds check in pick() and no checked add in
# add_bounded()'s return; an unconstrained function keeps its checks.
if on "linear-based check elimination"; then
    "$BIN" build tests/pass/linear_elimination.snru -o "$TMP/linelim" --emit-c "$TMP/linelim.c" >/dev/null 2>&1
    pick_body=$(sed -n '/^static inline int64_t saanru_f_pick(/,/^}/p' "$TMP/linelim.c")
    add_body=$(sed -n '/^static inline int64_t saanru_f_add_5f_bounded(/,/^}/p' "$TMP/linelim.c")
    if printf '%s' "$pick_body" | grep -q 'saanru_idx(' ||
        printf '%s' "$add_body" | grep '__kresult' | grep -q 'saanru_add_i(' ||
        ! printf '%s' "$add_body" | grep -q '(int64_t)(v_x) + (int64_t)(v_y)'; then
        echo "FAIL (linear-based check elimination)"
        printf '%s\n' "$pick_body" | sed 's/^/    /'
        printf '%s\n' "$add_body" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi
if on "an unconstrained index keeps its bounds check"; then
    cat > "$TMP/unbounded.snru" <<'KR'
fn pick(a: &[i64; 4], x: i64) -> i64 {
    return a[x];
}

fn main() {
    let a = [1, 2, 3, 4];
    println(pick(&a, 1));
}
KR
    "$BIN" build "$TMP/unbounded.snru" -o "$TMP/unbounded" --emit-c "$TMP/unbounded.c" >/dev/null 2>&1
    if ! sed -n '/^static inline int64_t saanru_f_pick(/,/^}/p' "$TMP/unbounded.c" | grep -q 'saanru_idx('; then
        echo "FAIL (unconstrained index must keep its bounds check)"
        fail=$((fail + 1))
    fi
fi

# Linear arithmetic proving: clauses needing linear reasoning are proved, and a
# clause that is merely not provable stays runtime-checked.
if on "linear proving"; then
    lin_proved=$("$BIN" contracts tests/pass/linear_contracts.snru 2>&1 | grep -c 'ensures      result == a + b  \[proved: linear\]')
    lin_ge=$("$BIN" contracts tests/pass/linear_contracts.snru 2>&1 | grep -c 'ensures      result >= b  \[proved: linear\]')
    lin_comm=$("$BIN" contracts tests/pass/linear_contracts.snru 2>&1 | grep -c 'ensures      result == b + a  \[proved: linear\]')
    lin_neg=$("$BIN" contracts tests/pass/linear_contracts.snru 2>&1 | grep -c 'ensures      result == x  \[proved: linear\]')
    lin_not=$("$BIN" contracts tests/pass/linear_contracts.snru 2>&1 | grep -c 'not_proved ensures      result >= 1  \[runtime-checked\]')
    if [ "$lin_proved" -ne 1 ] || [ "$lin_ge" -ne 1 ] || [ "$lin_comm" -ne 1 ] || [ "$lin_neg" -ne 1 ] || [ "$lin_not" -ne 1 ]; then
        echo "FAIL (linear proving: sum=$lin_proved ge=$lin_ge comm=$lin_comm dneg=$lin_neg unproved=$lin_not)"
        "$BIN" contracts tests/pass/linear_contracts.snru 2>&1 | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# Integer-aware proving: strict facts imply strict conclusions, x >= 0 && x != 0
# tightens to x >= 1, and non-strict assumptions do NOT prove strict conclusions.
if on "integer contract proving"; then
    intrep=$("$BIN" contracts tests/pass/integer_contracts.snru 2>&1)
    a1=$(printf '%s\n' "$intrep" | grep -c 'ensures      b >= a + 1  \[proved: linear\]')
    a2=$(printf '%s\n' "$intrep" | grep -c 'ensures      result != 0  \[proved: interval\]')
    a3=$(printf '%s\n' "$intrep" | grep -c 'ensures      x >= 1  \[proved: interval\]')
    if [ "$a1" -ne 1 ] || [ "$a2" -ne 1 ] || [ "$a3" -ne 1 ]; then
        echo "FAIL (integer contract proving: strict=$a1 nonzero=$a2 atleast=$a3)"
        printf '%s\n' "$intrep" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi
if on "non-strict assumptions prove no strict conclusions"; then
    cat > "$TMP/nonstrict.snru" <<'KR'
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
    nonstrict=$("$BIN" contracts "$TMP/nonstrict.snru" 2>&1 | grep -c '\[proved')
    if [ "$nonstrict" -ne 2 ]; then
        echo "FAIL (non-strict assumptions must not prove strict conclusions; proved lines: $nonstrict)"
        "$BIN" contracts "$TMP/nonstrict.snru" 2>&1 | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# Optional SMT backend: with a solver (SAANRU_SMT or z3 on PATH) the nonlinear
# contracts are proved with rule "smt"; without one they stay runtime-checked.
solver_ok=0
if [ -n "${SAANRU_SMT:-}" ] && [ -x "$SAANRU_SMT" ]; then
    solver_ok=1
elif command -v z3 >/dev/null 2>&1; then
    solver_ok=1
fi
[ "$solver_ok" -eq 1 ] || skip "SMT proofs (z3)"
if on "SMT proving"; then
    smt_rep=$("$BIN" contracts tests/pass/smt_contracts.snru 2>&1)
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
fi

# Some questions about products have no end, so the solver gets a few seconds.
if [ "$solver_ok" -eq 1 ]; then
    if on "a solver that never answers"; then
        cat > "$TMP/cubes.snru" <<'EOF'
fn cubes(a: i64, b: i64, c: i64) -> bool
    requires { a > 0 && b > 0 && c > 0 && a < 1000 && b < 1000 && c < 1000 }
    ensures { a * a * a + b * b * b != c * c * c }
{
    true
}
fn main() { println(cubes(1, 2, 3)); }
EOF
        if ! perl -e 'alarm 60; exec @ARGV' "$BIN" check "$TMP/cubes.snru" >/dev/null 2>&1; then
            echo "FAIL (a check waits for a solver that never answers)"
            fail=$((fail + 1))
        fi
    fi
fi

# One that calls everything proved makes a wrong invariant count, and only that. No index is
# used without a check because of it, and contracts are still checked.
if on "a solver that lies"; then
    printf '#!/bin/sh\ncat >/dev/null\necho unsat\n' > "$TMP/liar.sh"
    chmod +x "$TMP/liar.sh"
    cat > "$TMP/lie.snru" <<'EOF'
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
        SAANRU_SMT="$TMP/liar.sh" "$BIN" run $how "$TMP/lie.snru" 2>&1 | grep -c '::Err(bounds in `sum`: index -5 out\|::Err(contract in `small`: post'
    done > "$TMP/note"
    if [ "$(tr '\n' ' ' < "$TMP/note")" != "2 2 " ]; then
        echo "FAIL (a solver that lies switches off a check)"
        SAANRU_SMT="$TMP/liar.sh" "$BIN" run "$TMP/lie.snru" 2>&1 | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# Starting it takes longer than a check, so it is asked about nothing but claims that are
# open: none in a program without any, nor in one in which all are proved.
if on "questions for the solver"; then
    printf '#!/bin/sh\ncat >/dev/null\necho asked >> "%s"\necho unknown\n' "$TMP/asked" > "$TMP/solver.sh"
    chmod +x "$TMP/solver.sh"
    SAANRU_SMT="$TMP/solver.sh" "$BIN" check benchmarks/real/gunzip.snru >/dev/null 2>&1
    SAANRU_SMT="$TMP/solver.sh" "$BIN" check benchmarks/real/http.snru --lib >/dev/null 2>&1
    # What is open in the library is no question of the program.
    SAANRU_SMT="$TMP/solver.sh" "$BIN" check examples/web/main.snru >/dev/null 2>&1
    few=$(cat "$TMP/asked" 2>/dev/null | wc -l | tr -d ' ')
    SAANRU_SMT="$TMP/solver.sh" "$BIN" check tests/pass/smt_contracts.snru >/dev/null 2>&1
    if [ "$few" -ne 0 ] || [ ! -s "$TMP/asked" ]; then
        echo "FAIL (the solver is asked $few questions that need no answer)"
        fail=$((fail + 1))
    fi
fi

# What the program does not use of the library is left out, and the rest is complete.
if on "the library is checked once"; then
    for f in examples/closures.snru examples/web/main.snru examples/ui/*/src/main.snru tests/net/client.snru tests/net/js.snru tests/net/python.snru; do
        SAANRU_DEBUG=1 "$ABS_BIN" check "$f" 2>&1 | grep 'again with all of the library' | sed "s|^|    $f: |"
    done > "$TMP/note"
    if [ -s "$TMP/note" ]; then
        echo "FAIL (the library is checked twice)"
        head -20 "$TMP/note"
        fail=$((fail + 1))
    fi
fi

# Running sums are proved not to overflow.
if on "running sums are proved"; then
    if "$BIN" proofs tests/pass/running_sums.snru | grep '\[unproved\]'; then
        echo "FAIL (every addition of running_sums.snru should be proved)"
        fail=$((fail + 1))
    fi
fi

# Bounds elimination for a square: 0 <= x*x < 4 for x in [-1,1].
if on "the index is a square"; then
    "$BIN" build tests/pass/smt_bounds.snru -o "$TMP/smtbounds" --cc-flags "" >/dev/null 2>&1
    "$BIN" build tests/pass/smt_bounds.snru -o "$TMP/smtbounds" --emit-c "$TMP/smtbounds.c" >/dev/null 2>&1
    sq_checks=$(sed -n '/^static inline int64_t saanru_f_pick_5f_sq(/,/^}/p' "$TMP/smtbounds.c" | grep -c 'saanru_idx(')
    if [ "$sq_checks" -ne 0 ]; then
        echo "FAIL (the index is a square below 4, but its check remains: $sq_checks)"
        fail=$((fail + 1))
    fi
fi

# --require-proved: every ensures and every call-site precondition must be
# statically discharged.
if on "--require-proved, a fully proved file"; then
    if ! "$BIN" check --require-proved tests/pass/features.snru >/dev/null 2>&1; then
        echo "FAIL (check --require-proved should pass for a fully proved file)"
        fail=$((fail + 1))
    fi
fi
if on "--require-proved, SMT clauses"; then
    "$BIN" check --require-proved tests/pass/smt_contracts.snru >/dev/null 2>&1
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
fi
if on "--require-proved JSON diagnostic"; then
    rp_json=$("$BIN" check --json --require-proved tests/fail/invariant_unsound.snru 2>/dev/null)
    if ! printf '%s' "$rp_json" | grep -q '"code":"E_UNPROVED_CONTRACT"'; then
        echo "FAIL (--require-proved JSON diagnostic)"
        fail=$((fail + 1))
    fi
fi

# Modular preconditions: calls whose preconditions are proved are reported, and
# a call with a provably false precondition is a compile error.
if on "modular precondition proving"; then
    call_proofs=$("$BIN" contracts tests/pass/modular_contracts.snru 2>&1 | grep -c 'scale -> checked_div call .*\[proved: interval\]')
    main_proofs=$("$BIN" contracts tests/pass/modular_contracts.snru 2>&1 | grep -c 'main -> scale call .*\[proved: interval\]')
    if [ "$call_proofs" -ne 1 ] || [ "$main_proofs" -ne 1 ]; then
        echo "FAIL (modular precondition proving: scale->checked_div=$call_proofs main->scale=$main_proofs)"
        "$BIN" contracts tests/pass/modular_contracts.snru 2>&1 | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi
if on "a precondition that is false"; then
    if "$BIN" check tests/fail/precondition_violated.snru >/dev/null 2>&1; then
        echo "FAIL (provably false precondition should be rejected)"
        fail=$((fail + 1))
    fi
fi

# Interval soundness: abs over [-10, 3] proves <= 10 (not <= 3), and division
# by a negative constant does not prove a positive bound.
if on "interval soundness"; then
    int_rep=$("$BIN" contracts tests/pass/interval_contracts.snru 2>&1)
    abs_ok=$(printf '%s\n' "$int_rep" | grep -c 'abs_range ensures      result <= 10  \[proved: interval\]')
    abs_bad=$(printf '%s\n' "$int_rep" | grep -c 'abs_small ensures      result <= 3  \[runtime-checked\]')
    div_bad=$(printf '%s\n' "$int_rep" | grep -c 'div_neg  ensures      result <= 0  \[runtime-checked\]')
    if [ "$abs_ok" -ne 1 ] || [ "$abs_bad" -ne 1 ] || [ "$div_bad" -ne 1 ]; then
        echo "FAIL (interval soundness: abs_ok=$abs_ok abs_bad=$abs_bad div_bad=$div_bad)"
        printf '%s\n' "$int_rep" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# Rust unit tests for the compiler itself (interval arithmetic soundness).
if command -v cargo >/dev/null 2>&1; then
    if SLOW=1 on "cargo test"; then
        if ! cargo test --release --quiet >/dev/null 2>&1; then
            echo "FAIL (cargo test)"
            cargo test --release 2>&1 | tail -20 | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    fi
fi

# Static contract proving: range analysis must discharge the provable clauses
# and leave the precondition (which is assumed, not proved) runtime-checked.
if on "static proving"; then
    proofs=$("$BIN" contracts tests/pass/provable.snru 2>&1)
    proved=$(printf '%s\n' "$proofs" | grep -c '\[proved')
    if [ "$proved" -lt 5 ]; then
        echo "FAIL (static proving: expected at least 5 proved clauses, got $proved)"
        printf '%s\n' "$proofs" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# Proved ranges must remove the checks: this program's checked build has no
# overflow or bounds helpers in its body.
if on "proved arithmetic has no checks"; then
    if "$BIN" build tests/pass/checked_arith.snru -o "$TMP/ca" --emit-c "$TMP/ca.c" >/dev/null 2>&1; then
        body=$(sed -n '/^static inline saanru_unit saanru_f_main() {/,$p' "$TMP/ca.c")
        if printf '%s' "$body" | grep -qE 'saanru_(add|sub|mul)_i\(|saanru_idx\('; then
            echo "FAIL (checked build still emits checks for proved arithmetic)"
            printf '%s\n' "$body" | grep -E 'saanru_(add|sub|mul)_i\(|saanru_idx\(' | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    else
        echo "FAIL (could not build checked_arith)"
        fail=$((fail + 1))
    fi
fi

# Language server: a scripted session (initialize, diagnostics, hover,
# definition, shutdown) over real JSON-RPC framing.
if command -v python3 >/dev/null 2>&1; then
    if SLOW=1 on "lsp session"; then
        if ! python3 tests/lsp_test.py >/dev/null 2>&1; then
            echo "FAIL (lsp session)"
            python3 tests/lsp_test.py 2>&1 | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    fi
fi

# saanru bind: C code gets and gives what the declarations say, and what is left out has a
# reason. Without a C compiler the header is read as it is.
if on "saanru bind"; then
    bad=""
    mkdir -p "$TMP/bind"
    cp tests/bind/use.snru "$TMP/bind/"
    "$BIN" bind tests/bind/sample.h --out "$TMP/bind/sample.snru" 2>"$TMP/note" || bad="$bad status"
    grep -q '^20 function(s) bound, 4 left out$' "$TMP/note" || bad="$bad count"
    out=$("$BIN" run "$TMP/bind/use.snru" --cc-flags tests/bind/sample.c 2>&1)
    [ "$out" = "$(cat tests/bind/use.out)" ] || bad="$bad calls"
    for line in 'extern fn sample_hash(text: CStr, len: u64) -> u64;' 'extern fn sample_name(id: i32) -> Ptr;' \
        'extern fn sample_open(path: CStr, mode: i32) -> Ptr;' 'extern fn sample_move(in_: &mut SamplePoint, match_: f64);' \
        '// sample_log: it takes `...`; put a C function of your own around it' '// sample_long: it gives back a `long double`'; do
        grep -qxF "$line" "$TMP/bind/sample.snru" || bad="$bad [$line]"
    done
    CC=no-such-compiler "$BIN" bind tests/bind/sample.h 2>/dev/null | grep -qxF 'extern fn sample_add(a: i32, b: i32) -> i32;' || bad="$bad plain"
    "$BIN" bind no-such.h >/dev/null 2>&1 && bad="$bad missing"
    # A header of the system, by its name.
    "$BIN" bind math.h --only hypot 2>/dev/null | grep -q '^extern fn hypot(.*: f64, .*: f64) -> f64;$' || bad="$bad math.h"
    if [ -n "$bad" ]; then
        echo "FAIL (saanru bind:$bad)"
        printf '%s\n' "$out" | sed 's/^/    /'
        fail=$((fail + 1))
    fi
fi

# saanru doc: renders Markdown from /// and //! comments, and doc comments do
# not disturb checking, running or formatting.
if on "saanru doc"; then
    doc=$("$BIN" doc tests/doc/sample.snru 2>&1)
    if ! printf '%s' "$doc" | grep -q '^# sample$' ||
        ! printf '%s' "$doc" | grep -q 'A small documented module used to test' ||
        ! printf '%s' "$doc" | grep -q '### `struct Point`' ||
        ! printf '%s' "$doc" | grep -q '### `fn add(a: i64, b: i64) -> i64`' ||
        ! printf '%s' "$doc" | grep -q '### `fn id<T>(x: T) -> T`' ||
        ! printf '%s' "$doc" | grep -q 'Shows the point as'; then
        echo "FAIL (saanru doc)"
        printf '%s\n' "$doc" | sed 's/^/    /' | head -20
        fail=$((fail + 1))
    fi
fi
if on "saanru doc: tasks and functions of other languages"; then
    if ! "$BIN" doc tests/doc/languages.snru | diff - tests/doc/languages.md; then
        echo "FAIL (saanru doc: tasks and functions of other languages)"
        fail=$((fail + 1))
    fi
fi
if on "saanru doc --out"; then
    "$BIN" doc tests/doc/sample.snru --out "$TMP/saanru_docs" >/dev/null 2>&1
    if [ ! -f "$TMP/saanru_docs/sample.md" ]; then
        echo "FAIL (saanru doc --out)"
        fail=$((fail + 1))
    fi
fi

# Machine-readable diagnostics for agents: valid JSON, with file and phase.
if command -v python3 >/dev/null 2>&1; then
    if on "--json diagnostics"; then
        out=$("$BIN" check --json tests/fail/move_error.snru 2>/dev/null)
        if ! printf '%s' "$out" | python3 -c '
import json, sys
diag = json.loads(sys.stdin.read())
assert diag["phase"] == "check", diag
assert diag["code"] == "E_MOVED_VALUE", diag
assert diag["file"].endswith("move_error.snru"), diag
assert diag["line"] > 0 and diag["col"] > 0, diag
assert "moved value" in diag["message"], diag
'; then
            echo "FAIL (--json diagnostics)"
            printf '    %s\n' "$out"
            fail=$((fail + 1))
        fi
    fi
fi

# Targets: the native target must build and run; the other Apple architecture
# must at least produce a binary of the right architecture.
if [ "$(uname -s)" = "Darwin" ]; then
    if on "arm64 target output"; then
        if "$BIN" build tests/pass/hello.snru -o "$TMP/hello_arm" --target aarch64-apple-darwin >/dev/null 2>&1; then
            if [ "$("$TMP/hello_arm" 2>&1)" != "$(cat tests/pass/hello.out)" ]; then
                echo "FAIL (arm64 target output)"
                fail=$((fail + 1))
            fi
        else
            echo "FAIL (arm64 target build)"
            fail=$((fail + 1))
        fi
    fi
    if on "x86_64 target build"; then
        if "$BIN" build tests/pass/hello.snru -o "$TMP/hello_x86" --target x86_64-apple-darwin >/dev/null 2>&1 &&
            file "$TMP/hello_x86" | grep -q x86_64; then
            :
        else
            echo "FAIL (x86_64 target build)"
            fail=$((fail + 1))
        fi
    fi
    if on "unknown target"; then
        if "$BIN" build tests/pass/hello.snru -o "$TMP/hello_bad" --target no-such-target >/dev/null 2>&1; then
            echo "FAIL (unknown target should be rejected)"
            fail=$((fail + 1))
        fi
    fi
fi

# Random loops, borrows, casts and narrow integers on both backends.
if command -v cc >/dev/null 2>&1; then
    if SLOW=1 on "state fuzz"; then
        if ! out=$(python3 tests/state_fuzz.py --runs 60 2>&1); then
            echo "FAIL (state fuzz)"
            printf '%s\n' "$out" | head -40
            fail=$((fail + 1))
        fi
    fi
fi

# Layout: trees of boxes whose places are those in a browser. `tests/ui/css_compare.py` found that
# out and wrote them down.
if SLOW=1 on "layout, interpreted"; then
    if ! "$BIN" run --interp tests/ui/places.snru <tests/ui/trees.txt 2>&1 | cmp -s - tests/ui/trees.out; then
        echo "FAIL (layout, interpreted)"
        fail=$((fail + 1))
    fi
fi
if command -v cc >/dev/null 2>&1; then
    if on "layout, native"; then
        if ! "$BIN" run tests/ui/places.snru <tests/ui/trees.txt 2>&1 | cmp -s - tests/ui/trees.out; then
            echo "FAIL (layout, native)"
            fail=$((fail + 1))
        fi
    fi
fi

# How much a window does after each kind of event: not more than before. And many random events
# for a `list`, which take the interpreter too long.
if command -v cc >/dev/null 2>&1; then
    if SLOW=1 on "work of a window" && ! "$BIN" run benchmarks/ui/bench.snru 2>&1 | cmp -s - benchmarks/ui/bench.out; then
        echo "FAIL (work of a window)"
        fail=$((fail + 1))
    fi
    if on "sparse edits to a million rows" && ! "$BIN" run benchmarks/ui/row_index.snru 2>&1 | cmp -s - benchmarks/ui/row_index.out; then
        echo "FAIL (sparse edits to a million rows)"
        fail=$((fail + 1))
    fi
    if on "random lists" && ! "$BIN" run tests/pass/ui_list.snru 1000 2>&1 | cmp -s - tests/pass/ui_list.out; then
        echo "FAIL (random lists)"
        fail=$((fail + 1))
    fi
fi

case "$BIN" in /*) FULL="$BIN" ;; *) FULL="$PWD/$BIN" ;; esac
# Windows with events as from a user, on macOS on the screen and on Linux without one, where Vulkan
# may draw on the CPU. `window TITLE PROGRAM PLAY [ARGUMENT]` plays PLAY.txt and compares what the
# program says with PLAY_expected.txt, or on Linux with PLAY_expected.linux.txt if that is there.
# It is a case of its own, or belongs to the open one if that has its title. The same for `seen`.
# A step comes 30 ms after the one before. On a slow machine that can be too early, so after each one the play
# also waits until the program has done it. Not where something always moves, where the test is about what
# comes meanwhile, or where the play says itself when to wait for that.
play_of() { # a play
    case $1 in
        controls/* | worker | newest | port | late) cat "$W/$1.txt" ;;
        *) if grep -q '^settle' "$W/$1.txt"; then cat "$W/$1.txt"; else awk '{ print } $1 != "quit" { print "settle" }' "$W/$1.txt"; fi ;;
    esac | sed "s#SHOT#$TMP/shot#" | tr '\n' ';'
}
window() {
    open_is "$1" || LANE=screen on "$1" || return 0
    windows_open || return 0
    local want="$W/$3_expected.txt"
    [ "$SYSTEM" = Linux ] && [ -f "${want%.txt}.linux.txt" ] && want="${want%.txt}.linux.txt"
    "$BIN" build "$W/$2.snru" -o "$TMP/window" --cc-flags "$(cc_flags_of "$W/$2.snru")" >"$TMP/note" 2>&1 &&
        SAANRU_UI_PLAY="$(play_of "$3")" on_screen "$TMP/window" ${4:+"$4"} >"$TMP/said" 2>&1
    sed "s#$TMP/##" "$TMP/said" | cmp -s - "$want" && return
    echo "FAIL ($1)"
    sed "s#$TMP/##" "$TMP/said" | diff "$want" - | head -12 | sed 's/^/    | /'
    fail=$((fail + 1))
}
seen() { # what, a command
    local what="$1"
    shift
    open_is "$what" || LANE=${LANE:-screen} on "$what" || return 0
    [ "$case_kind" != screen ] || windows_open || return 0
    "$@" >"$TMP/note" 2>&1 && return
    echo "FAIL ($what)"
    sed 's/^/    | /' "$TMP/note"
    fail=$((fail + 1))
}
# A Mac has one screen, so all test runs on it take turns, and so does what is started with
# `flock /tmp/saanru-window.lock`. It is perl because macOS has no `flock`. Who waits for ten
# minutes goes on without: something else may be wrong, such as that lock around this script.
on_screen() {
    [ "$SYSTEM" = Darwin ] || { "$@"; return; }
    perl -MFcntl=:flock -e '
        my $late = shift;
        $^F = 255;
        if (!-e $late && open(my $lock, ">>", "/tmp/saanru-window.lock")) {
            my $tries = 0;
            until (flock($lock, LOCK_EX | LOCK_NB)) {
                if (++$tries > 6000) { open(my $f, ">", $late); last }
                select(undef, undef, undef, 0.1);
            }
            exec { $ARGV[0] } @ARGV;
        }
        exec { $ARGV[0] } @ARGV;' "$TMP/late" "$@"
}
# Whether a window can be opened. Linux finds out with the first one.
windows_open() {
    if [ -z "$windows" ]; then
        windows=no
        "$BIN" build "$W/main.snru" -o "$TMP/window" >"$TMP/note" 2>&1
        if SAANRU_UI_PLAY=quit "$TMP/window" >/dev/null 2>"$TMP/note"; then windows=yes; else why="windows ($(head -1 "$TMP/note"))"; fi
    fi
    [ "$windows" = yes ] || { leave_out "$why"; return 1; }
}
W=tests/ui/window
SYSTEM=$(uname)
windows=no
if [ "$SYSTEM" = Darwin ]; then
    windows=yes
elif [ "$SYSTEM" = Linux ] && command -v cc >/dev/null 2>&1; then
    windows=""
    # A font that is the same everywhere, and the keys that the plays have.
    unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY
    export SAANRU_UI_FONT="DejaVu Sans" SAANRU_UI_MONO="DejaVu Sans Mono" SAANRU_UI_KEYS=mac
fi
if [ "$windows" != no ]; then
    if LANE=screen on "window" "picture of a window"; then
        window "window" main events
        seen "picture of a window" [ -s "$TMP/shot" ]
    fi
    # Typing in several lines, undo, the Edit menu, and the bars at the side.
    window "editing in a window" edit edit
    # Glass, 3D and what is on its way: where the pointer finds things, and that there are pictures.
    if LANE=screen on "looks of a window" "pictures of looks"; then
        window "looks of a window" looks looks
        seen "pictures of looks" [ -s "$TMP/shot3.png" ]
    fi
    # A dialog, a window on glass without a title, and questions of the system.
    window "dialog in a window" dialog dialog
    # All that elements hear of: the pointer, the focus, scrolling and frames, and timers and the clipboard. `tests/web/ui.py` plays the same in a page.
    window "what elements hear of in a window" pointer pointer
    seen "the same in a window for tests" sh -c "'$FULL' run $W/pointer.snru -- test 2>&1 | cmp - $W/pointer_expected.txt && '$FULL' run --interp $W/pointer.snru -- test 2>&1 | cmp - $W/pointer_expected.txt"
    # A slider, bars, tabs and tips: how they are moved, and pictures of them. Then with a finger, which a Mac does not have. `tests/web/ui.py` plays both in a page.
    if LANE=screen on "controls of a window" "pictures of controls"; then
        window "controls of a window" controls/main controls/events
        seen "pictures of controls" python3 -B "$W/controls/controls.py" "$TMP/shot1.png" "$TMP/shot2.png" "$TMP/shot3.png" "$TMP/shot4.png"
    fi
    if [ "$SYSTEM" = Linux ]; then window "a finger in a window" controls/main controls/touch; fi
    seen "controls in a window for tests" sh -c "'$FULL' run $W/controls/main.snru -- test 2>&1 | cmp - $W/controls/events_expected.txt && '$FULL' run --interp $W/controls/main.snru -- test 2>&1 | cmp - $W/controls/events_expected.txt"
    # A million rows of several heights with headers. `tests/web/ui.py` plays the same in a page.
    window "rows of several heights in a window" rows rows
    window "indexed rows in a window" indexed_rows rows
    # Headings, a bar at the bottom and a table with `position: sticky`.
    window "sticky elements in a window" sticky sticky
    # Several windows: each with its own size, focus, dialog, menu and question, and closed while something is open in it.
    if LANE=screen on "several windows" "pictures of several windows" "new size of a second window"; then
        window "several windows" windows windows
        seen "pictures of several windows" python3 -B "$W/windows.py" "$TMP/shot1.png" "$TMP/shot2.png" "$TMP/shot3.png"
        # It has to be drawn for each new size by itself, and not only with the next thing that happens.
        sizes=""
        for size in "400 260" "300 200" "420 280" "310 190" "400 260"; do sizes="${sizes}size $size;wait 100;"; done
        for new in "" "$sizes"; do
            SAANRU_UI_TIMES=1 SAANRU_UI_PLAY="click 100 20;wait 200;window 1;${new}wait 200;quit" on_screen "$TMP/window" 2>&1 >/dev/null | sed -n 's/ frames.*//p' >"$TMP/frames${new:+ more}"
        done
        seen "new size of a second window" sh -c "test \"\$(cat '$TMP/frames more')\" -ge \$((\$(cat '$TMP/frames') + 3))"
    fi
    # A window that ends while the first frame is drawn, by an error and by itself. Mesa then compiles shaders in a thread
    # of its own, with libraries that `exit` takes down, and `stop.c` gives it time to notice.
    if [ "$SYSTEM" = Linux ] && LANE=screen on "end of a window that is still drawn" && windows_open; then
        said=""
        for job in "stop:wait 1000" main:quit; do
            "$BIN" build "$W/${job%%:*}.snru" -o "$TMP/window" --cc-flags "$W/stop.c" >"$TMP/note" 2>&1 &&
                said="$said$(SAANRU_UI_PLAY="${job#*:}" timeout 60 "$TMP/window" 2>&1 >/dev/null | sed -n 's/^runtime error.*`update`: //p'; echo "${PIPESTATUS[0]}") "
        done
        if [ "$said" != "index 3 out of bounds for array of length 3
2 0 " ]; then
            echo "FAIL (end of a window that is still drawn): $said"
            fail=$((fail + 1))
        fi
    fi
    window "veto and save on application quit" quit quit
    window "visual selection in input and textarea" bidi bidi
    window "way of the caret in both directions" walk walk
    seen "shaped caret and queued input" on_screen sh "$W/input.sh" "$TMP/window-input"
    # The menu bar, context menus, dropdowns and shortcuts. No menu is shown, only what would be in it.
    window "menus of a window" menu menu
    # Words that are selected, and the menu of a field. Then with the keys of Linux.
    window "selecting in a window" select select
    SAANRU_UI_KEYS=linux window "selecting with the keys of Linux" select select_linux
    window "window with tasks" tasks tasks
    # A program that is slow with what it hears, and a picture just before the end.
    if LANE=screen on "slow program in a window" "picture of a slow program"; then
        rm -f "$TMP/shot1.png"
        window "slow program in a window" late late
        seen "picture of a slow program" [ -s "$TMP/shot1.png" ]
    fi
    # A call of C that takes 3 s, on a thread that a task waits for: input arrives and is shown meanwhile.
    window "window with a worker" worker worker
    # A thread of C sends to a port: the messages come at once, and between them nothing computes.
    window "window with a port" port port
    # Several frames while the system is busy: the newest one has to be on the screen, not only drawn.
    if [ "$SYSTEM" = Darwin ]; then window "newest frame of a window" newest newest; fi
    # Icons and images: the script writes them, and looks at what the window made of them.
    if LANE=screen on "window with icons and images" "pictures of icons and images"; then
        mkdir -p "$TMP/pictures"
        python3 -B "$W/pictures/pictures.py" make "$TMP/pictures"
        window "window with icons and images" pictures/main pictures/events "$TMP/pictures"
        seen "pictures of icons and images" python3 -B "$W/pictures/pictures.py" check "$TMP/shot"
    fi
    # More letters and icons than the sheets have room for that a window begins with.
    if LANE=screen on "sheets of letters that grow" "pictures of that many letters"; then
        # The offscreen Linux host, like a Retina Mac, starts with two pixels per point.
        window "sheets of letters that grow" letters/main letters/events
        seen "pictures of that many letters" python3 -B "$W/letters/letters.py" "$TMP/shot1.png" "$TMP/shot2.png"
    fi
    if LANE=screen on "window beyond glyph atlas capacity" "pictures beyond glyph atlas capacity"; then
        window "window beyond glyph atlas capacity" letters/capacity letters/capacity
        seen "pictures beyond glyph atlas capacity" python3 -B "$W/letters/capacity.py" "$TMP/shot1.png" "$TMP/shot2.png"
    fi
    # Files that are dropped on it, and how it looks before.
    if LANE=screen on "files dropped on a window" "pictures of that"; then
        window "files dropped on a window" drop/main drop/events
        seen "pictures of that" python3 -B "$W/drop/drop.py" "$TMP/shot"
    fi
    # Files that the user opens with it, a second start, notifications, and the icon beside the clock. Then a desktop that does all that over
    # D-Bus, and on a Mac the system itself for the files.
    window "what the system tells a program" told/main told/events "http://x.y/?a%20b"
    SLOW=1 seen "the same from the desktop" on_screen python3 -B "$W/told.py" "$BIN"
    # Pictures that a program makes from others, for which it needs no window.
    if SLOW=1 on "pictures from others" "what is in them"; then
        mkdir -p "$TMP/remade"
        python3 -B "$W/remake.py" make "$TMP/remade"
        "$BIN" build "$W/remake.snru" -o "$TMP/remake" >"$TMP/note" 2>&1
        check "pictures from others" 0 "$("$TMP/remake" "$TMP/remade" 2>&1 | diff - "$W/remake_expected.txt" >>"$TMP/note"; echo $?)"
        check "what is in them" 0 "$(python3 -B "$W/remake.py" check "$TMP/remade" >"$TMP/note" 2>&1; echo $?)"
    fi
    # Pictures of files in a background, which the script looks at. `tests/web/ui.py` does the same with a page.
    if LANE=screen on "surfaces of a window" "pictures of surfaces"; then
        window "surfaces of a window" surfaces/main surfaces/events
        seen "pictures of surfaces" python3 -B "$W/surfaces/surfaces.py" check "$TMP/shot"
    fi
    # Matrices, gradients, blend modes, pictures that move, and planes that go through each other.
    if LANE=screen on "graphics of a window" "pictures of graphics"; then
        mkdir -p "$TMP/pictures"
        python3 -B "$W/graphics.py" make "$TMP/pictures"
        window "graphics of a window" graphics graphics "$TMP/pictures"
        seen "pictures of graphics" python3 -B "$W/graphics.py" check "$TMP/shot1.png" "$TMP/shot2.png" "$TMP/shot3.png" "$TMP/shot4.png"
    fi
    # What a program draws by itself. `tests/web/ui.py` plays the same in a page.
    if LANE=screen on "canvas in a window" "pictures of a canvas"; then
        window "canvas in a window" canvas canvas
        seen "pictures of a canvas" python3 -B "$W/canvas.py" "$TMP/shot1.png" "$TMP/shot2.png"
    fi
    seen "canvas in a window for tests" sh -c "'$FULL' run $W/canvas.snru -- test 2>&1 | cmp - $W/canvas_test.txt && '$FULL' run --interp $W/canvas.snru -- test 2>&1 | cmp - $W/canvas_test.txt"
    # Fonts that the program has with it, which the script makes. How wide the texts are is what Chrome says too.
    if LANE=screen on "window with fonts of its own" "fonts in a window for tests" && windows_open; then
        cp -R "$W/fonts" "$TMP/fonts"
        python3 -B "$TMP/fonts/make.py" make "$TMP/fonts/files"
        W=$TMP window "window with fonts of its own" fonts/main fonts/play
        seen "fonts in a window for tests" sh -c "'$FULL' run $TMP/fonts/main.snru -- test 2>&1 | cmp - $W/fonts/expected.txt && '$FULL' run --interp $TMP/fonts/main.snru -- test 2>&1 | cmp - $W/fonts/expected.txt"
    fi
    # What a screen reader finds in a window, asked for as another program would. On Linux that needs no
    # bus: the program has one of its own for this.
    if LANE=screen on "window for a screen reader"; then
        "$BIN" build "$W/reader.snru" -o "$TMP/window" >"$TMP/note" 2>&1
        if [ "$SYSTEM" = Darwin ] && SAANRU_UI_PLAY="read;quit" on_screen "$TMP/window" 2>/dev/null | grep -q '^read: another Space'; then
            leave_out "a window for a screen reader (another program is in full screen)"
        else
            window "window for a screen reader" reader reader
        fi
    fi
    if [ "$SYSTEM" = Linux ] && LANE=screen on "split editor with an X11 screen reader" && windows_open; then
        if command -v xvfb-run >/dev/null 2>&1 && command -v xauth >/dev/null 2>&1; then
            seen "split editor with an X11 screen reader" python3 -B "$W/split_editor.py" "$FULL"
        else
            leave_out "split editor with an X11 screen reader (needs Xvfb and xauth)"
        fi
    fi
    # A program as a phone has it, what does not fit at any size, and the small window in which one chooses.
    LANE=screen SLOW=1 seen "preview of a program" on_screen python3 -B tests/preview_test.py "$FULL"
    # These open none.
    LANE=short seen "starter at every size" sh -c "cd examples/ui/starter && '$FULL' test && '$FULL' sizes --touch"
    LANE=short seen "gallery at every size" sh -c "cd examples/ui/gallery && '$FULL' sizes --touch"
    LANE=short seen "example with a window" sh -c "cd examples/ui/tasks && '$FULL' test"
    LANE=short seen "virtual table and command palette example" sh -c "cd examples/ui/gallery && '$FULL' test"
    LANE=short seen "shared document in two panes" sh -c "cd examples/ui/split_editor && '$FULL' test"
    LANE=short seen "example with several windows" sh -c "cd examples/ui/notes && '$FULL' test"
    LANE=short seen "example with covers" sh -c "cd examples/ui/covers && '$FULL' test"
fi
unset SAANRU_UI_FONT SAANRU_UI_MONO SAANRU_UI_KEYS

# A window with CSS of Tailwind, and the messages about classes that cannot be used.
if on "ui with CSS" && ! (cd tests/ui/app && "$FULL" run --interp main.snru 2>&1 | cmp -s - expected.txt && "$FULL" run main.snru 2>&1 | cmp -s - expected.txt); then
    echo "FAIL (ui with CSS)"
    fail=$((fail + 1))
fi
if on "messages about CSS"; then
    said=$(cd tests/ui/app && "$FULL" check wrong.snru 2>&1)
    if [ $? -ne 1 ] || [ "$said" != "$(cat tests/ui/app/wrong.txt)" ]; then
        echo "FAIL (messages about CSS)"
        fail=$((fail + 1))
    fi
fi

# Random windows and events, against what the script works out.
if command -v cc >/dev/null 2>&1; then
    if SLOW=1 on "ui fuzz"; then
        if ! out=$(python3 tests/ui_fuzz.py --runs 30 2>&1); then
            echo "FAIL (ui fuzz)"
            printf '%s\n' "$out" | head -40
            fail=$((fail + 1))
        fi
    fi
fi

# Runtime errors must also stop the native program, with the same exit status.
if command -v cc >/dev/null 2>&1; then
    for f in tests/runtime_fail/*.snru; do
        lane_of "$f"
        on "$f, stopped by a run-time error" || continue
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
    # What a case needs of it is built by the first that does.
    saanru_bin="$PWD/target/release/saanru"
    library_folder() {
        [ -d "$TMP/library" ] && return
        mkdir -p "$TMP/library"
        cp tests/library/* examples/csv/* "$TMP/library"
        printf 'name,city\n"a ""b""",Oslo\nc,Rome\n' > "$TMP/library/p.csv"
    }
    built() { # a library, flags...: its file, for a command in the folder
        local name=$1
        shift
        [ -e "$name.dylib" ] || [ -e "lib$name.so" ] || env -u SAANRU_PATH "$saanru_bin" build "$name.snru" --lib "$@" >/dev/null 2>&1
        if [ -e "$name.dylib" ]; then echo "$name.dylib"; else echo "./lib$name.so"; fi
    }
    if on "library from C" "library from Python"; then
        library_folder
        if ! (cd "$TMP/library" && env -u SAANRU_PATH "$saanru_bin" build geo.snru --lib) >/dev/null 2>&1; then
            echo "FAIL (library build)"
            fail=$((fail + 1))
        else
            actual=$(cd "$TMP/library" && cc host.c geo.dylib -o host 2>/dev/null || cc host.c ./libgeo.so -o host; cd "$TMP/library" && ./host)
            if [ "$actual" != "$(cat tests/library/host_c.out)" ]; then
                echo "FAIL (library from C)"
                fail=$((fail + 1))
            fi
            actual=$(cd "$TMP/library" && python3 -u host.py 2>&1)
            if [ "$actual" != "$(cat tests/library/host_py.out)" ]; then
                echo "FAIL (library from Python)"
                diff <(printf '%s\n' "$actual") tests/library/host_py.out | sed 's/^/    /'
                fail=$((fail + 1))
            fi
        fi
    fi
    # Buffers of the caller, from C (with threads) and from Python; and the CSV
    # library against its oracle, from both.
    library() { # name, expected output, command run in the library's folder
        on "library: $1" || return 0
        library_folder
        actual=$(cd "$TMP/library" && eval "$3" 2>&1)
        local status=$?
        if [ "$status" -ne 0 ] || [ "$actual" != "$2" ]; then
            echo "FAIL (library: $1, exit $status)"
            diff <(printf '%s\n' "$actual") <(printf '%s\n' "$2") | head -20 | sed 's/^/    /'
            fail=$((fail + 1))
        fi
    }
    library "buffers from C" "$(cat tests/library/spans_c.out)" 'cc spans_host.c "$(built spans)" -lpthread -o spans_host && ./spans_host'
    library "buffers from Python" "$(cat tests/library/spans_py.out)" 'built spans >/dev/null; python3 -u spans_host.py'
    # A host finds the library from any folder: by the path in the library on macOS, by
    # the one it was linked with on Linux. Flags can give the library another name.
    library "host in another folder" "$(cat tests/library/host_c.out)" 'built geo >/dev/null; lib=geo.dylib; [ -e $lib ] || lib=$PWD/libgeo.so; cc host.c "$lib" -o away && cd / && "$OLDPWD/away"'
    if [ "$(uname)" = Darwin ]; then
        library "name from the flags" "@rpath/named.dylib" '"$saanru_bin" build geo.snru --lib -o named --cc-flags "-install_name @rpath/named.dylib" >/dev/null 2>&1 && otool -D named.dylib | tail -n 1'
    fi
    library "floats in other locales" done 'cc decimal_host.c "$(built decimal --strict-exports)" -o decimal_host && ./decimal_host'
    library "threads in a library" "$(cat tests/library/crew_c.out)" '"$saanru_bin" build crew.snru --lib >/dev/null && cc crew_host.c "$(built crew)" -lpthread -o crew_host && ./crew_host'
    if [ "$PYTHON_OK" -eq 1 ]; then
        library "Python in it, from C" "$(cat tests/library/guest_c.out)" 'cc guest_host.c "$(built guest)" -lpthread -o guest_host && ./guest_host'
        library "Python in it, from Python" "$(cat tests/library/guest_py.out)" 'built guest >/dev/null; python3 -u guest_host.py'
    fi
    library "failed calls keep no memory" "$(cat tests/library/retain_c.out)" 'cc retain_host.c "$(built retain)" -o rh && ./rh'
    library "strict exports" 1 '"$saanru_bin" build spans.snru --lib --strict-exports >/dev/null 2>&1; echo $?'
    library "CSV filter" 0 'built csvfilter --strict-exports >/dev/null; python3 -B check.py csvfilter.py --runs 1500 >check.txt || cat check.txt; echo $?'
    library "CSV filter from C" "$(printf 'kept 1 of 2 rows\nname,city\n"a ""b""",Oslo')" 'cc csvfilter_host.c "$(built csvfilter --strict-exports)" -o cf && ./cf city Oslo < p.csv'
    library "CSV filter has no effects" 0 '"$saanru_bin" check csvfilter.snru --lib --allow-effects none >/dev/null; echo $?'
fi

# `saanru run` on native code: built once, then reused. It must behave exactly
# like the interpreter, down to the text of runtime errors.
entries() { find "$SAANRU_CACHE" -mindepth 1 -maxdepth 1 2>/dev/null | wc -l | tr -d ' '; }
if command -v cc >/dev/null 2>&1; then
    for f in tests/pass/*.snru; do
        lane_of "$f"
        on "$f, first" "$f, again" || continue
        check "$f, first" "$(cat "${f%.snru}.out")" "$("$BIN" run "$f" 2>&1)"
        check "$f, again" "$(cat "${f%.snru}.out")" "$("$BIN" run "$f" 2>&1)"
    done
    for f in tests/runtime_fail/*.snru; do
        # Only the interpreter knows which call used up the stack.
        case "$f" in */stack_overflow*) continue ;; esac
        lane_of "$f"
        for j in "" --json; do
            on "$f $j" || continue
            check "$f $j" "$("$BIN" run --interp $j "$f" 2>&1; echo $?)" "$("$BIN" run $j "$f" 2>&1; echo $?)"
        done
    done
    on "stack overflow" && check "2" "$("$BIN" run tests/runtime_fail/stack_overflow.snru >/dev/null 2>&1; echo $?)"

    if on "arguments, stdin, status" "one entry" "compiler called once" "edited module" \
        "damaged entry" "ten at once" "ten at once, entries"; then
        SAANRU_CACHE="$TMP/cache2"
        printf 'fn main() -> i64 {\n    println(arg(0), arg(1), stdin_read_all());\n    return 7;\n}\n' > "$TMP/a.snru"
        want="$TMP/a.snru one two
7"
        check "arguments, stdin, status" "$want" "$(printf two | "$BIN" run "$TMP/a.snru" one; echo $?)"
        check "one entry" 1 "$(entries)"
        # A second run must not need the compiler any more.
        printf '#!/bin/sh\necho called >> "%s/cc.log"\nexec cc "$@"\n' "$TMP" > "$TMP/mycc"
        chmod +x "$TMP/mycc"
        printf two | CC="$TMP/mycc" "$BIN" run "$TMP/a.snru" one >/dev/null
        printf two | CC="$TMP/mycc" "$BIN" run "$TMP/a.snru" one >/dev/null
        check "compiler called once" 1 "$(wc -l < "$TMP/cc.log" | tr -d ' ')"
        # An edit, also in a module, is a new program.
        mkdir -p "$TMP/edit"
        printf 'mod m;\nfn main() { println(m::f()); }\n' > "$TMP/edit/main.snru"
        printf 'fn f() -> i64 { return 1; }\n' > "$TMP/edit/m.snru"
        a=$("$BIN" run "$TMP/edit/main.snru" 2>&1)
        printf 'fn f() -> i64 { return 2; }\n' > "$TMP/edit/m.snru"
        check "edited module" "1 2" "$a $("$BIN" run "$TMP/edit/main.snru" 2>&1)"
        # An entry whose source does not match is replaced, not run.
        for d in "$SAANRU_CACHE"/*/; do echo damaged > "$d/program.c"; printf '#!/bin/sh\necho wrong\n' > "$d/program"; done
        check "damaged entry" 2 "$("$BIN" run "$TMP/edit/main.snru" 2>&1)"
        # Many first runs at once.
        SAANRU_CACHE="$TMP/cache3"
        for i in 1 2 3 4 5 6 7 8 9 10; do "$BIN" run "$TMP/edit/main.snru" > "$TMP/race$i" 2>&1 & done
        wait
        check "ten at once" "10" "$(cat "$TMP"/race* | grep -cx 2)"
        check "ten at once, entries" 1 "$(entries)"
        SAANRU_CACHE="$TMP/cache"
    fi
    # Large local arrays and deep recursion work as in the interpreter.
    printf 'fn f(n: i64) -> i64 { let a = [n; 60]; if n == 0 { return 0; } return f(n - 1) + a[3] - a[2] + 1; }\nfn main() { let mut a = [0; 2000000]; a[1999999] = f(19000); println(a[1999999]); }\n' > "$TMP/big.snru"
    on "big stack" && check 19000 "$("$BIN" run "$TMP/big.snru" 2>&1)"
    # --no-check drops contracts only: bounds that a contract proved are back.
    printf 'fn at(a: &[i64; 4], x: i64) -> i64 requires { x >= 0 && x < 4 } { return a[x]; }\nfn main() { let a = [1, 2, 3, 4]; println(at(&a, arg_count() + 8)); }\n' > "$TMP/nc.snru"
    on "--no-check" && check "$("$BIN" run --interp --no-check "$TMP/nc.snru" 2>&1)" "$("$BIN" run --no-check "$TMP/nc.snru" 2>&1)"
    # Overflow stays an error at every width: without contracts the flag changes nothing.
    for e in '9223372036854775807 + n' '(250 as u8) + (n as u8) + 10' '-((-127 - n) as i8)' '(2147483647 as i32) + (n as i32)' \
        '(n as u64) - (2 as u64)' '(4294967296 as u64) * (4294967296 as u64) * (n as u64)' 'abs(-9223372036854775807 - n)'; do
        printf 'fn main() { let n = arg_count(); println(%s); }\n' "$e" > "$TMP/nc.snru"
        on "overflow with --no-check stops: $e" "overflow with --no-check, interpreter: $e" "overflow with --no-check, native: $e" || continue
        want=$("$BIN" run --interp "$TMP/nc.snru" 2>&1; echo $?)
        check "overflow with --no-check stops: $e" 2 "$(printf '%s\n' "$want" | tail -1)"
        check "overflow with --no-check, interpreter: $e" "$want" "$("$BIN" run --interp --no-check "$TMP/nc.snru" 2>&1; echo $?)"
        check "overflow with --no-check, native: $e" "$want" "$("$BIN" run --no-check "$TMP/nc.snru" 2>&1; echo $?)"
    done
    # `saanru build` leaves what lies next to the output alone, and nothing of its own
    # behind, also when the C compiler fails.
    mkdir -p "$TMP/beside"
    cp tests/gpu/threads.snru "$TMP/beside/prog.snru"
    for job in "0:" "0:--gpu fib" "1:--link no_such_library"; do
        on "build leaves its neighbours alone (${job#*:})" || continue
        for f in prog.c prog.metal.m; do echo mine > "$TMP/beside/$f"; done
        # shellcheck disable=SC2086
        (cd "$TMP/beside" && "$ABS_BIN" build prog.snru ${job#*:}) >/dev/null 2>&1
        code=$?
        check "build leaves its neighbours alone (${job#*:})" "${job%%:*} mine mine prog.c prog.metal.m prog.snru" \
            "$code $(cd "$TMP/beside" && cat prog.c prog.metal.m 2>/dev/null | tr '\n' ' ')$(ls -A "$TMP/beside" | grep -vx prog | tr '\n' ' ' | sed 's/ $//')"
    done
fi
# `saanru test`: both backends report the same, except where the stack ran out,
# and one broken test does not touch the next.
for j in "" --json; do
    for f in tests/runner/*.snru; do
        lane_of "$f"
        on "test $f $j" || continue
        check "test $f $j" \
            "$("$BIN" test --interp $j "$f" 2>&1 | grep -v 'test_deep\|:2:37'; echo "${PIPESTATUS[0]}")" \
            "$("$BIN" test $j "$f" 2>&1 | grep -v 'test_deep\|:2:37'; echo "${PIPESTATUS[0]}")"
    done
done
on "tests after a crash" && check "test test_after ... ok
8 test(s), 5 failed" "$("$BIN" test tests/runner/crash_test.snru 2>&1 | tail -2)"

# Without a compiler, with a broken one, or with no place for the cache, the
# interpreter takes over and says so.
printf 'fn main() { println(5); }\n' > "$TMP/five.snru"
on "no compiler" && check "5 1" "$(CC=/nonexistent/cc "$BIN" run "$TMP/five.snru" 2>"$TMP/note") $(grep -c 'note: using the interpreter' "$TMP/note")"
on "broken compiler" && check "5 1" "$(CC=/usr/bin/false "$BIN" run "$TMP/five.snru" 2>"$TMP/note") $(grep -c 'note: using the interpreter' "$TMP/note")"
if command -v cc >/dev/null 2>&1; then
    on "no cache directory" && check "5 1" "$(SAANRU_CACHE=/dev/null/x "$BIN" run "$TMP/five.snru" 2>"$TMP/note") $(grep -c 'note: using the interpreter' "$TMP/note")"
fi
printf 'extern fn nowhere_to_be_found(x: i64) -> i64;\nfn main() { println(1); println(nowhere_to_be_found(1)); }\n' > "$TMP/ext.snru"
on "native-only program that does not link" && check 1 "$(CC=/usr/bin/false "$BIN" run "$TMP/ext.snru" 2>/dev/null; echo $?)"

# What `contracts`, `check` and `audit` report, including the right file for
# modules, nested modules and generic functions.
P=tests/policies
places() { "$BIN" contracts --json $P/main.snru | sed -E 's/.*"file":"([^"]*)","line":([0-9]+).*"fn":"([^"]*)","kind":"([^"]*)".*"role":"([^"]*)".*/\1:\2 \3 \4 \5/'; }
on "contracts name their file" && check "$P/main.snru:5 main -> shapes::area::square call obligation
$P/shapes/area.snru:2 shapes::area::square requires assumption
$P/shapes/area.snru:3 shapes::area::square ensures obligation
$P/math.snru:4 math::one ensures obligation
$P/math.snru:8 math::pick<i64> ensures obligation" "$(places)"
on "no contracts, as JSON" && check "" "$("$BIN" contracts --json $P/divides.snru)"
on "check --json success" && check "{\"event\":\"summary\",\"schema\":1,\"file\":\"$P/divides.snru\",\"status\":\"ok\",\"contracts\":{\"proved\":0,\"unproved\":0,\"assumed\":0},\"functions\":0,\"with_ensures\":0}" \
    "$("$BIN" check --require-proved --json $P/divides.snru)"
policy() { # file, flags...: codes with line and function, then the exit code
    local f=$1
    shift
    "$BIN" check "$P/$f" --json "$@" | sed -nE 's/.*"line":([0-9]+).*"code":"([A-Z_]+)".*/\2 \1/p' | tr '\n' ' '
    echo "${PIPESTATUS[0]}"
}
on "no traps: division" && check "E_UNPROVED_TRAP 1 E_UNPROVED_TRAP 1 1" "$(policy divides.snru --no-traps)"
on "no traps: proved" && check "0" "$(policy total.snru --no-traps --require-proved --require-contracts --allow-effects print)"
on "no traps: negative numbers" && check "0" "$(policy negative.snru --no-traps)"
on "no traps: input piece by piece" && check "0" "$(policy lines.snru --no-traps --allow-effects input,files,print)"
on "missing contracts" && check "E_MISSING_CONTRACT 3 E_MISSING_CONTRACT 7 1" "$(policy effects.snru --require-contracts)"
on "effects" && check "E_EFFECT 11 E_EFFECT 3 1" "$(policy effects.snru --allow-effects print)"
on "effects allowed" && check "0" "$(policy effects.snru --allow-effects print,files,env)"
on "effects of C functions" && check "E_EFFECT 17 E_EFFECT 5 E_EFFECT 9 1" "$(policy c_calls.snru --allow-effects print)"
on "unknown effect" && check "2" "$("$BIN" check $P/effects.snru --allow-effects disk 2>/dev/null; echo $?)"
on "preconditions at calls" && check "bad contract
closure in clos contract
closure in val contract
meth contract
rec stack" "$("$BIN" audit --json $P/requires.snru | sed -nE 's/.*"event":"trap".*"fn":"([^"]*)","kind":"([a-z]*)".*/\1 \2/p' | grep -v overflow | sort)"
if command -v python3 >/dev/null 2>&1; then
    # It runs all programs, also those that write files.
    LANE=files on "audit lists every runtime error" && check 0 "$(python3 tests/audit_check.py >"$TMP/note" 2>&1; echo $?)"
    if command -v cc >/dev/null 2>&1 && [ "$(uname -s)" != Windows_NT ]; then
        LANE=short seen "terminal picker filter and PTY" python3 -B examples/picker/check.py --compiler "$FULL"
    fi
    LANE=short seen "source highlighting byte ranges" "$FULL" test registry-saanru/highlight/0.2.0/src/lib.snru
    if [ "$PYTHON_OK" -eq 1 ] && command -v cc >/dev/null 2>&1; then
        SAANRU_PARTS=all SAANRU_CACHE="$TMP/parts-python" LANE=short seen "C parts retain functions used by Python macros" \
            sh -c '"$1" run tests/native/python_values.snru > "$2/parts.out" 2>&1 && cmp tests/native/python_values.out "$2/parts.out" && ls "$SAANRU_CACHE"/objects/*/runtime.o >/dev/null' sh "$FULL" "$TMP"
    fi
    SLOW=1 on "CommonMark 0.31.2 renderer" && check 0 "$("$BIN" build examples/commonmark/main.snru -o "$TMP/saanru-mark" >"$TMP/note" 2>&1 &&
        python3 -B examples/commonmark/check.py "$TMP/saanru-mark" >>"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "nothing left behind by errors" && check 0 "$(python3 tests/fault_test.py "$BIN" --few --seconds 1 >"$TMP/note" 2>&1; echo $?)"
    open_is "nothing left behind by errors" && grep -q '^skip' "$TMP/said" && skip "what errors leave behind (a C compiler with AddressSanitizer)"
    LANE=time on "files, stdin and pipes piece by piece" && check 0 "$(python3 -B tests/stream_test.py "$BIN" >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "folders and settings" && check 0 "$(python3 -B tests/files_test.py "$BIN" >"$TMP/note" 2>&1; echo $?)"
    LANE=time on "what changes in a folder" && check 0 "$(python3 -B tests/follow_test.py "$BIN" --runs 4 >"$TMP/note" 2>&1; echo $?)"
    LANE=time on "real programs" && check 0 "$(python3 tests/real_test.py >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "C library as in the headers" && check 0 "$(python3 tests/libc_check.py >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "the first of several errors" && check 0 "$(python3 -B tests/order_fuzz.py "$BIN" --runs 12 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "f32 has the bits Python gets" && check 0 "$(python3 tests/f32_model.py --runs 12 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "floats as text as Python has them" && check 0 "$(python3 tests/float_model.py --runs 5000 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "u64 has the values Python predicts" && check 0 "$(python3 tests/u64_model.py --runs 12 >"$TMP/note" 2>&1; echo $?)"
    on "claims that must stay open" && check "$(grep -o 'assert(' tests/proofs_open.snru | wc -l | tr -d ' ') 0" "$("$BIN" contracts tests/proofs_open.snru >"$TMP/note" 2>&1; echo "$(grep -c ' assert .*runtime-checked' "$TMP/note") $(grep -c ' assert .*proved:' "$TMP/note")")"
    on "what a match tells the prover" && check 0 "$("$BIN" contracts tests/pass/match_facts.snru 2>/dev/null | grep -vc 'proved: interval\|proved: linear')"
    SLOW=1 on "proofs about random data" && check 0 "$(python3 tests/data_fuzz.py --runs 60 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "proofs of random programs" && check 0 "$(python3 tests/proof_fuzz.py --runs 120 >"$TMP/note" 2>&1; echo $?)"
    if on "evidence: verified from the file" "evidence: adds up without the compiler" "evidence: of another program is refused"; then
        "$BIN" proofs examples/closures.snru -o "$TMP/evidence.json" >/dev/null 2>&1
        check "evidence: verified from the file" 0 "$("$BIN" proofs examples/closures.snru --verify "$TMP/evidence.json" >"$TMP/note" 2>&1; echo $?)"
        check "evidence: adds up without the compiler" 0 "$(python3 tools/check_evidence.py "$TMP/evidence.json" >"$TMP/note" 2>&1; echo $?)"
        check "evidence: of another program is refused" 1 "$("$BIN" proofs examples/threads.snru --verify "$TMP/evidence.json" >"$TMP/note" 2>&1; echo $?)"
    fi
    # That the `else` never runs is proved, so what is in it is nothing to prove.
    printf 'fn f(x: i64, y: i64) {\n    if x == x { } else { println(y + 2); }\n}\nfn main() { f(1, 2); }\n' > "$TMP/never.snru"
    on "evidence: of code that never runs" && check 0 "$("$BIN" proofs "$TMP/never.snru" -o "$TMP/never.json" >"$TMP/note" 2>&1 && "$BIN" proofs "$TMP/never.snru" --verify "$TMP/never.json" >"$TMP/note" 2>&1; echo $?)"
    # The limit of `x >> 10` is the largest number that evidence does not have as text.
    printf 'fn f(x: i64) -> i64 { (x >> 10) / 4 }\nfn main() { println(f(5000)); }\n' > "$TMP/limit.snru"
    on "evidence: with a limit just below 2^53" && check 0 "$("$BIN" proofs "$TMP/limit.snru" -o "$TMP/limit.json" >"$TMP/note" 2>&1 && "$BIN" proofs "$TMP/limit.snru" --verify "$TMP/limit.json" >"$TMP/note" 2>&1; echo $?)"
    if on "evidence: a sum too large to check"; then
        # The search can find a proof for the outer addition whose scaled claim does not fit i128.
        cat >"$TMP/large.snru" <<'EOF'
fn f(u: u64) -> u64 {
    let w = (18446744073709551615 as u64) / 2;
    (4 + u) + w / 18446744073709551615
}
fn main() {}
EOF
        check "evidence: a sum too large to check" 0 "$("$BIN" proofs "$TMP/large.snru" -o "$TMP/large.json" >"$TMP/note" 2>&1 && "$BIN" proofs "$TMP/large.snru" --verify "$TMP/large.json" >"$TMP/note" 2>&1; echo $?)"
    fi
    for how in "" --interp; do
        on "programs that must stop do ($how)" || continue
        # shellcheck disable=SC2086
        "$BIN" test tests/proofs_must_trap.snru $how >"$TMP/note" 2>&1
        check "programs that must stop do ($how)" "0 same" "$(grep -cE 'wrong proof|\.\.\. ok' "$TMP/note") $(sed -n 's/^\([0-9]*\) test(s), \([0-9]*\) failed$/\1 \2/p' "$TMP/note" | awk '{ print ($1 == $2 && $1 > 20) ? "same" : "different" }')"
    done
    # Each would keep 16 KB and more.
    printf 'mod std;\nfn main() { for i in 0..8000 { spawn(|| { assert(i >= 0, "i"); }); } }\n' >"$TMP/left.snru"
    SLOW=1 on "threads that nobody joins leave nothing" && check "0 small" "$("$BIN" build "$TMP/left.snru" -o "$TMP/left" >"$TMP/note" 2>&1
        python3 -c 'import resource, subprocess, sys
status = subprocess.run(sys.argv[1:]).returncode
most = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss * (1 if sys.platform == "darwin" else 1024)
print(status, "small" if most < 50e6 else most)' "$TMP/left" 2>>"$TMP/note")"
    SLOW=1 on "threads and shared storage" && check 0 "$(python3 tests/race_fuzz.py --plain --runs 80 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "tasks take the same turns in both backends" && check 0 "$(python3 tests/task_fuzz.py --runs 80 >"$TMP/note" 2>&1; echo $?)"
    for name in values serial family; do
        on "parallel recursion ($name, 1 threads)" "parallel recursion ($name, 2 threads)" "parallel recursion ($name, 8 threads)" || continue
        "$BIN" run --interp "tests/recursion/$name.snru" >"$TMP/want" 2>&1
        "$BIN" build "tests/recursion/$name.snru" --parallel -o "$TMP/recursion" >"$TMP/note" 2>&1
        for threads in 1 2 8; do
            check "parallel recursion ($name, $threads threads)" same "$(SAANRU_THREADS=$threads "$TMP/recursion" 2>&1 | cmp -s - "$TMP/want" && echo same || echo different)"
        done
    done
    # In an `attempt` a loop uses other threads only if no error can come up in it.
    cat >"$TMP/sure.snru" <<'KR'
mod std;
fn scale(a: &mut [f64; 1000], by: f64) { let mut i = 0; while i < 1000 { a[i] = sqrt(i as f64) * by; i = i + 1; } }
fn count(n: i64) -> i64 { let mut s = 0; let mut i = 0; while i < 1000 { s = s + i * n; i = i + 1; } s }
fn main() {
    let mut a = [0.0; 1000];
    { let r = &mut a; println(std::task::attempt(|| { scale(r, 2.0); }).is_ok()); }
    println(a[4], std::task::attempt(|| -> i64 { count(9000000000000000) }).is_err());
}
KR
    on "threads inside of an attempt" && check "1 1
true
4.000000 true" "$("$BIN" build "$TMP/sure.snru" --parallel -o "$TMP/sure" --emit-c "$TMP/sure.c" >"$TMP/note" 2>&1
        echo "$(grep -c '= saanru_threads(true);' "$TMP/sure.c") $(grep -c '= saanru_thread_count();' "$TMP/sure.c")"; SAANRU_THREADS=8 "$TMP/sure" 2>&1)"
    on "the first error of a parallel loop" && check "$("$BIN" run --interp tests/runtime_fail/parallel_first.snru 2>&1 | sed -n 1,2p; echo "exit ${PIPESTATUS[0]}")" "$(
        "$BIN" build tests/runtime_fail/parallel_first.snru --parallel -o "$TMP/first" >"$TMP/note" 2>&1
        SAANRU_THREADS=8 "$TMP/first" 2>&1; echo "exit $?")"
    # `metal` falls back to the normal version where there is no GPU.
    for job in programs:trees,span,even,walk,ack,ways,chain,swing,lent,low,high,deep threads:fib stops:grow; do
        name=${job%%:*}
        on "recursion on the GPU ($name, off)" "recursion on the GPU ($name, host)" \
            "recursion on the GPU ($name, metal)" "recursion on the GPU ($name, auto)" || continue
        "$BIN" build "tests/gpu/$name.snru" -o "$TMP/ongpu" >"$TMP/note" 2>&1
        "$TMP/ongpu" >"$TMP/want" 2>&1; echo "exit $?" >>"$TMP/want"
        "$BIN" build "tests/gpu/$name.snru" --gpu "${job#*:}" -o "$TMP/ongpu" >"$TMP/note" 2>&1
        for how in off host metal auto; do
            check "recursion on the GPU ($name, $how)" same "$({ SAANRU_GPU=$how "$TMP/ongpu" 2>&1; echo "exit $?"; } | cmp -s - "$TMP/want" && echo same || echo different)"
        done
    done
    SLOW=1 on "random recursion as on the GPU" && check 0 "$(python3 tests/gpu/fuzz.py "$BIN" 25 3 >"$TMP/note" 2>&1; echo $?)"
    printf 'fn f(x: f64, n: i64) -> i64 { if n == 0 { return 0; } return f(x * 0.5, n - 1); }\nfn g(n: i64) -> i64 { println(n); if n == 0 { return 0; } return g(n - 1); }\nfn main() { println(f(1.0, 3) + g(2)); }\n' >"$TMP/no.snru"
    on "GPU: refuses numbers with a point" && check 1 "$("$BIN" build "$TMP/no.snru" --gpu f -o "$TMP/no" 2>&1 | grep -c 'takes or returns a `f64`')"
    on "GPU: refuses effects" && check 1 "$("$BIN" build "$TMP/no.snru" --gpu g -o "$TMP/no" 2>&1 | grep -c 'cannot run on the GPU: it has effects')"
    on "GPU: refuses unknown functions" && check 1 "$("$BIN" build "$TMP/no.snru" --gpu h -o "$TMP/no" 2>&1 | grep -c 'there is no function `h`')"
    SLOW=1 on "random asserts and decreases" && check 0 "$(python3 tests/assert_fuzz.py "$BIN" 300 3 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "random parallel recursion" && check 0 "$(python3 tests/recursion/fuzz.py "$BIN" 25 3 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "facts across assignments" && check 0 "$(python3 tests/assign_fuzz.py --runs 300 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "types and values of literals" && check 0 "$(python3 tests/literal_fuzz.py --runs 300 --seed 1 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "Map against a dict" && check 0 "$(python3 tests/map_model.py 25 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "Patterns against a model" && check 0 "$(python3 tests/pattern_model.py 12 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "Recursive enums against tuples" && check 0 "$(python3 tests/tree_model.py 12 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "Vec against a list" && check 0 "$(python3 tests/vec_model.py --runs 60 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "Vec with functions" && check 0 "$(python3 tests/vec_model.py --runs 40 --callbacks >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "layouts and sums of texts against Python" && check 0 "$(python3 tests/format_model.py 10 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "text functions against Python" && check 0 "$(python3 tests/text_model.py 100 >"$TMP/note" 2>&1; echo $?)"
    SLOW=1 on "SHA-256 against hashlib" && check 0 "$(python3 tests/hash_test.py "$BIN" >"$TMP/note" 2>&1; echo $?)"
fi

finish
[ -z "$worker" ] && [ "$list" = no ] || exit 0
report
