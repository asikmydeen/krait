# Defensive native code checks
Compiler source at cf101a7c7728c897df436581ae5634a72eee7a2b (Krait 0.2.3). The baseline used an archive of that revision and a locked release build. The same configurations ran again with the stricter host checks in this validation checkout. Apple M5 Pro, macOS 27.3 arm64, macOS SDK 27.3, Apple Clang 21.0.0, CPython 3.15.3, Node 24.22.2, Rust 1.98.1. No remote targets.

The release built successfully. All 179 sanitizer configurations passed. The 321-declaration ABI gate, six leak smoke tests and strict-C downstream client passed. The complete Apple leaks lane subsequently passed all 165 eligible programs.

## Commands
Run from the repository root. On this Mac the private PATH prefix supplied a `python3` symlink to Homebrew’s CPython 3.15; `KRAIT_PYTHON` chose that same Python for native executables.

```sh
cargo build --release --locked
CC=clang UBSAN_OPTIONS=halt_on_error=1:print_stacktrace=1 tests/sanitize_check.sh
CC=clang python3 -B tests/libc_check.py
```

To reproduce the independent C-client, coverage and six leak smoke runs, set `K` to the absolute path to the release binary, `ROOT` to the checkout, and `work` to an empty temporary directory.

```sh
cp "$ROOT"/tests/library/{geo.kr,host.c} "$work"
(cd "$work" && "$K" build geo.kr --lib --emit-c geo.c &&
 clang -std=c11 -pedantic-errors -Wall -Wextra -Werror host.c ./geo.dylib -o client &&
 ./client > actual && diff -u "$ROOT/tests/library/host_c.out" actual)
(cd "$work" && clang -std=c11 -w -O0 -g -fprofile-instr-generate -fcoverage-mapping geo.c host.c -o covered &&
 LLVM_PROFILE_FILE=geo.profraw ./covered > actual && diff -u "$ROOT/tests/library/host_c.out" actual &&
 xcrun llvm-profdata merge -sparse geo.profraw -o geo.profdata &&
 xcrun llvm-cov report ./covered -instr-profile=geo.profdata geo.c host.c)
cd "$ROOT"
for f in tests/pass/{vec_element_places,map_types,text_positions,task_threads}.kr tests/native/{python_values,rust_values}.kr; do
 "$K" build "$f" --cc-flags "-DKRAIT_CHECK_MEMORY" -o "$work/example" &&
 leaks --atExit -- "$work/example" || exit 1
done
```

## Scope

- Sanitizer run uses 171 functional executable fixtures under ASan+UBSan with output matching, 3 shared-library hosts with ASan+UBSan, and 5 TSan gates (3 executables, 2 library hosts). The 179 configurations include repeated programs. The baseline C hosts accepted an extra stdout line or a diagnostic on stderr when the expected success marker was present. The updated runner requires exact expected stdout, empty stderr and successful exit status. Four controlled shell outputs exercise this decision. The sanitizer-mode retention tests read live user bytes from the sanitizer allocator. In a separate Debian x86-64 guest the GCC 12.2 ASan and TSan libraries each measured a 4,096-byte allocation and its release. [Host gate control](gate-control.log) · [Linux allocator smoke](linux-allocator.log)
- Leak detection is explicitly disabled in the ASan run. The separately observed six Apple leaks results and instrumented-mode allocator behavior are in leaks-smoke.log. Apple's tool reported zero unreachable allocated bytes at exit on each run. The full lane skips JavaScript fixtures and Krait programs containing attempt(. [Full run](leaks-full.log) · [Runner](../../../tests/leak_check.sh)
- The sanitizer runner omits heap_free.kr's RSS threshold, skips native fixtures matching *javascript* on macOS, and does not instrument separately built CPython or Rust dependencies. ECMAScript checks need their own lane.
- libc.log compares 321 declarations (types, arity and widths, with source-listed exceptions) against this system's headers and verifies the compiler's suggested declarations. The generated executable retains the calls under a guard; it does not execute 321 real API operations.
- strict-abi.log is golden output from a strict C11 downstream client exercising arithmetic, a recoverable bounds error, Unicode string return and library deallocation.
- coverage.log uses Clang source-based coverage for a single generated C translation unit and its downstream C host on one invocation. geo.c 178/1088 lines, 31/171 functions, 46/158 branches. These numbers describe the integration fixture and generated support code. No aggregate coverage of all .kr programs, Rust compiler or foreign runtimes is claimed.
- LLVM documents ASan, UBSan, TSan and source-based coverage: https://clang.llvm.org/docs/AddressSanitizer.html https://clang.llvm.org/docs/UndefinedBehaviorSanitizer.html https://clang.llvm.org/docs/ThreadSanitizer.html https://clang.llvm.org/docs/SourceBasedCodeCoverage.html . Rust compiler support: https://rustc-dev-guide.rust-lang.org/sanitizers.html . CPython build options: https://docs.python.org/3.13/using/configure.html#cmdoption-with-address-sanitizer .
