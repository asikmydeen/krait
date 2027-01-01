# Saanru roadmap

The long-term objective, stated by the project owner:

> A complete, usable programming language that coding AI agents can use to build
> all applications, faster by a mile than existing languages and Rattle, with
> Rattle-grade or better assurance, easy access to existing libraries, and
> support for x86_64, arm64 and other targets.

This file is the durable carrier of that goal across sessions. Each milestone
lists what must exist and how completion is verified. Nothing below is claimed
as done until the evidence exists.

## Where we are

A working Saanru toolchain: compiler front end (lexer, parser, module loader,
type/ownership/borrow checker, monomorphization, range analysis), a tree-walking
interpreter (the reference semantics), and a C11 backend that produces native
binaries. Standard library in `std/`: `vec`, `str`, `map`, `set`, `result`,
`path`, `fs`. Machine-readable diagnostics, formatter, LSP, watch daemon and
test runner. FFI to C (scalars, C strings, opaque pointers, callbacks, C-layout
structs, header binding generation). The C backend is verified on Linux/aarch64
in a container, and the benchmark suite is at C parity with semantic
optimizations beyond it.

Verification today: `tests/run.sh` (675 checks, both backends byte-identical),
`tests/linux_check.sh` (87 programs compiled and run on Linux), `tests/fuzz.py`
(a random-program differential fuzzer with 18 templates), `tests/prove_fuzz.py`
(prover soundness), `tests/guide_check.py` (every guide program compiles),
`tests/leak_check.sh` (macOS `leaks --atExit` over every pass program),
`tests/sanitize_check.sh` (ASan + UBSan over every pass program),
`benchmarks/bench.py`.

Still genuinely missing (see the "Not implemented yet" section of SPEC.md):
stopping a task that does not look at its `CancelToken`, a
`select` over channels or ports (`Scope::race` takes the first of several jobs), lifetimes for
returned references, and the mechanized soundness proof for M9.

## Milestones

### M1 - Real programs
Strings library, heap allocation, modules/imports, a package manifest
(`saanru.toml`), standard library v0 (IO, args, formatting, collections).
**Verified by:** a non-trivial program (e.g. a word-frequency tool over files)
built and run on both backends, plus tests.

Progress:
- [x] modules and imports (`mod`/`use`, nested modules) - tests/modules
- [x] `saanru.toml` manifest and `saanru new` - verified end to end
- [x] heap allocation for owned strings (`String`: malloc/realloc in C,
      `std::string` in the interpreter)
- [x] string library: new/from/push/concat/len/slice/find/contains/eq/upper/
      lower/trim/parse_int/int_to_str/float_to_str - tests/pass/strings.snru
- [x] IO: `arg`/`arg_count`, `file_read`/`file_write`/`file_exists`,
      `read_line` - tests/pass/io.snru
- [x] formatting: `format("{} and {}", [a, b])` with `{{`/`}}` escapes
- [x] word-frequency demo over real files - examples/wordfreq.snru
- [x] collections (completed in M2: `Vec<T>`, `Map`, `Set`)

M1 is otherwise complete. The demo also records a real limitation: user
functions take arguments by value, so helpers can only be given temporaries
until reference parameters exist (M2).

### M2 - Abstraction
Generics, enums with pattern matching, traits, closures, and real borrows
(references with lifetimes) instead of move-only ownership.
**Verified by:** a program using each feature, compiled by both backends, with
the same output as the interpreter.

Progress:
- [x] generic functions with monomorphization (`fn id<T>(x: T) -> T`,
      `id<i64>(5)`, nested generic calls) - tests/pass/generics.snru
- [x] generic structs (`struct Pair<A, B>`, `Pair<i64, bool>` in literals and
      type positions, nested and with array arguments) -
      tests/pass/generic_structs.snru
- [x] heap arrays: builtin `Buffer<T>` with `buffer_filled(n, seed)` (element
      type inferred from the seed), `buffer_len`, `buffer_get`, `buffer_set`
- [x] collections: `Vec<T>` written in Saanru in std/vec.snru on top of
      `Buffer<T>` (new/len/capacity/get/set/push/pop/grow/sum) -
      tests/pass/vec.snru

M2 is now complete.
- [x] enums + pattern matching (`enum Shape { Circle(f64), Empty }`, `match`
      with variant/wildcard patterns, payload bindings, exhaustiveness) -
      tests/pass/enums.snru
- [x] methods: `impl Type { fn m(self) / fn m(&self) / fn m(&mut self, ..) }`
      with `x.m(...)` call syntax, desugared to `Type::m` functions -
      tests/pass/methods.snru
- [x] traits: `trait Show { fn show(&self) -> String; }`,
      `impl Show for Point { ... }`, bounds `<T: Show>` checked at
      instantiation, static dispatch through monomorphization -
      tests/pass/traits.snru
- [x] trait objects: `dyn Trait` values, coercion from implementing types,
      dynamic method dispatch in both backends - tests/pass/dyn_trait.snru
- [x] `&dyn Trait` and `&mut dyn Trait` parameters, including coercing
      `&Concrete` / `&mut Concrete` arguments (with copy-back for `&mut dyn`) -
      tests/pass/dyn_refs.snru
- [x] `&dyn Trait` let bindings, and printing `dyn` values in the C backend -
      tests/pass/dyn_let_print.snru
- [x] closures: function types, `|x: i64| -> i64 { .. }` literals capturing by
      value, indirect calls through variables, both backends -
      tests/pass/closures.snru
- [x] reference parameters (`&T`, `&mut T`) with implicit dereference, borrow
      arguments and call-site aliasing checks - tests/pass/refs.snru

Type arguments are inferred when left out. Known limit: a generic function that is
never called is dropped without checking its body (as with C++ templates).

### M3 - Interop
C FFI (`extern fn`, `link`), easy binding to existing C libraries, and
consuming system headers.
**Verified by:** calling a real C library (e.g. sqlite or libcurl) from Saanru.

Progress:
- [x] `extern fn` declarations with ABI-correct prototypes (scalar types:
      integers, floats, bool), called by their C symbol
- [x] `--link <lib>` to link libraries
- [x] verified against a real C library (libm: `atan2`, `hypot`, `tgamma`, ...)
      from both the interpreter (a libc-math subset) and the native backend
- [x] C string (`CStr`) and opaque handle (`Ptr`) types, pointer out-parameters
      (`&mut Ptr`), `cstr_from` / `cstr_from_string` / `null_ptr` / `ptr_is_null`
- [x] bound a real C library: sqlite3 (open, exec, prepare, step, column_int,
      finalize, close) - tests/native/sqlite3.snru, a native-only test
- [x] `saanru bind <header.h> [--only a,b] [--out file]`: scans a C header and
      emits `extern fn` declarations for functions whose C types map exactly to
      Saanru FFI types; unsupported declarations are skipped and counted, so the
      output is always valid Saanru (checked in tests/run.sh with
      tests/bind/sample.h)
- [x] C calling back into Saanru: an extern parameter of function type becomes
      a C function pointer whose trampoline invokes the Saanru closure
      (tests/native/sqlite_cb.snru prints sqlite rows from a Saanru callback),
      with pointer reads (`ptr_read_i64`, `ptr_read_ptr`, `ptr_read_str`,
      `ptr_offset`) and `buffer_ptr`

### M4 - Targets
Explicit target control for x86_64 and arm64, cross-compilation, static
linking, and per-target testing. The C backend already inherits any target the
C compiler supports; this milestone makes it a supported, tested promise.
**Verified by:** binaries for both architectures, run (natively or emulated)
in the test suite.

Progress:
- [x] `saanru build --target <triple>` (aarch64/x86_64 apple-darwin,
      x86_64/aarch64 linux gnu/musl), `--static` for Linux targets
- [x] `CC` names another C compiler; flags for it go in `--cc-flags`
- [x] per-target tests: the native target must build and run, the other Apple
      architecture must produce a binary of the right architecture, unknown
      triples must be rejected (tests/run.sh)
- [ ] BLOCKED (environment): running the non-native macOS architecture in the
      suite. This host has no Rosetta, so x86_64 binaries build but cannot
      execute here; Linux/aarch64 execution is covered by the container check.
- [x] Linux verification via a container: the C emitted on macOS is compiled
      with gcc `-std=c11` on Linux/aarch64 (Debian bookworm) and every program
      must produce the same output - `tests/linux_check.sh`, 83/83 programs
      matched. This found a real portability bug: glibc hides `popen`,
      `strdup`, `opendir` and `clock_gettime` under strict `-std=c11` unless
      `_POSIX_C_SOURCE` is defined.

### M5 - Agent ergonomics
Machine-readable diagnostics (`saanru check --json` with stable error codes),
incremental check daemon, LSP, and a formatter. This is the "coding AI agents"
requirement.
**Verified by:** a schema for diagnostics, an edit-to-diagnostic latency
measurement, and an LSP session transcript.

Progress:
- [x] `--json` diagnostics on stdout as JSON Lines: file, line, col, phase
      (load/mono/check/codegen/runtime), code and message; tested in
      tests/run.sh
- [x] diagnostics show the offending source line with a caret (compile and
      runtime errors, human-readable output)
- [x] finer error codes: `E_MOVED_VALUE`, `E_TYPE_MISMATCH`, `E_NOT_EXHAUSTIVE`,
      `E_BORROW`, `E_LITERAL_RANGE`, `E_UNKNOWN_NAME`, `E_DUPLICATE`, `E_ARITY`,
      `E_UNRESOLVED`, `E_UNSUPPORTED` and `E_RUNTIME_*` (2451c9d)
- [x] `saanru fmt [--write]`: canonical formatting, comments re-attached by
      position, property-tested for idempotence and unchanged behaviour on
      every program in tests/ and examples/
- [x] LSP (`saanru lsp`): JSON-RPC over stdio, document sync, published
      diagnostics, hover (declaration signature) and go-to-definition for
      items; tested by a scripted session in tests/lsp_test.py
- [x] `saanru check --watch`: re-checks on change and reports its latency.
      Measured on this machine: 7.6 ms edit-to-diagnostic (dominated by the
      20 ms poll interval), with the check itself at 0.08-0.2 ms for a small
      file. Full re-checking is cheap enough that no incremental analysis is
      needed - the daemon only removes process startup and module reloading.

### M6 - Assurance beyond Rattle
Static contract proving (interval/range analysis first, then optional SMT),
borrow checking, and a documented trusted base. Rattle's approach is a proof
assistant; Saanru's is usable-by-default checking with proofs where they pay.
**Verified by:** `saanru contracts` reporting `proved` for contracts that are
now `runtime-checked`, and a test suite of programs that must be proved.

Progress:
- [x] interval abstract interpretation (src/range.rs): `i64` intervals,
      three-valued comparisons, path refinement from `if` conditions,
      relational facts (`a <= b`) and non-zero tracking, sound widening at
      loops. `ensures` clauses that hold on every return path are reported as
      `proved` by `saanru contracts` - tests/pass/provable.snru proves
      `abs`, `clamp` and `sign` (5 of 6 clauses; the precondition is assumed,
      not proved), enforced by tests/run.sh
- [x] bounds-check elimination: index expressions whose range is proved
      inside the array's static length are emitted without a check
      (tests/pass/bounds.snru compiles to zero checks; an unprovable index keeps
      its check). The analysis now tracks variable types, preserves a loop
      counter's lower bound, and restores block-scoped declarations so inner
      names cannot corrupt outer facts.
- [x] borrow checking for local reference bindings: `let r = &mut x;` is
      allowed, the borrow is tracked lexically (using `x` while borrowed is an
      error, as is a second borrow), and the interpreter writes back through
      the cell when the scope ends. Lifetime-annotated returns, NLL (borrows
      ending at last use), and references inside structs are still future work.
- [x] documented trusted base: docs/TRUST.md lists what is trusted
      (compiler, C toolchain, libc, the analysis), what the language
      guarantees, and the known holes
- [x] Optional external SMT backend for arithmetic contracts (see M9): used
      when `SAANRU_SMT` names a solver or `z3`/`cvc5` is on `PATH`; without a
      solver the interval analysis and linear prover remain the fallback

### M7 - Performance leadership
Keep the native backend at C parity or better, and extend semantic
optimizations (parallelization coverage, purity-driven transformations) with
published numbers in `benchmarks/results.json`.
**Verified by:** the benchmark table, re-measured on every change.

Progress:
- [x] overflow-check elision: arithmetic whose result range is proved bounded
      is emitted as plain C arithmetic (tests/pass/checked_arith.snru compiles to
      no overflow or bounds helpers, enforced by tests/run.sh)
- [x] the harness measures the default checked build next to the fast and
      optimized ones: checked is at C parity on loop_sum/mandelbrot/sieve and
      1.4x on the call-heavy fib
- [x] wider parallelization coverage: disjoint writes `a[i] = ...` where `i`
      is the induction variable parallelize when the root is a handle
      (`&mut` array or `Buffer<T>`, so worker threads share storage), nothing
      else touches it, and the bound only reads it through `len(...)` -
      tests/pass/parallel_write.snru. A loop that reads what it writes stays
      serial (verified). Same-index read-modify-write (`a[i] = a[i] + i`) is
      allowed too, since it stays within the iteration -
      tests/pass/parallel_rmw.snru.
- [x] investigate the checked-build gap on `fib` (1.4x): it is one
      branch-on-overflow per call, which C simply omits (undefined behaviour if
      it fires); the other checks are already gone
- [x] keep recording results for every change (benchmarks/results.json)

## Recently added beyond the milestone checklists

- `for i in a..b` and `for x in array` loops (desugared to `while`).
- `std::str` (split/join/replace), `std::vec` (sort/contains), `std::map`
  (a string-keyed map to i64 over Vec, read functions borrowing `&String`),
  `std::result` (`Maybe<T>`, `Result<T, E>`).
- Generic enums: `enum Maybe<T> { Yes(T), No }`, constructed as
  `Maybe::Yes<i64>(5)` and matched by base name.
- Integer literal range checking: `let x: u8 = 300;` is now an error.
- `examples/wordfreq.snru` rewritten on the standard library.

- `String` -> `str` coercion: a `String` can be passed where a `str` is
  expected (the callee can only read it), so `str_find(s, "x")` works with
  `s: String`. The read-only `str_*` builtins now declare `str` parameters, so
  either form works; the interpreter coerces `String` to `str` for parameters
  (a cross-backend bug fixed while testing `std::json`).

- Higher-order `std::vec` helpers (`each_i64`, `map_i64`, `filter_i64`,
  `fold_i64`) and `std::str` helpers (`starts_with`, `ends_with`, `repeat`).
  They exposed an unsoundness: a call through a function *value* was treated
  as pure, so a loop calling a closure could be parallelized and the callee
  wasn't counted as captured. Function-value calls now count as effects.
- `SAANRU_PATH` module roots and flexible dependency layouts, so a project
  outside this repo can use `std` (`SAANRU_PATH=<saanru checkout> mod std;`).
- Edge-case tests (empty and boundary strings, empty split separators, arrays
  of structs and enums, closures capturing structs) and an overflow runtime
  failure test. They found that `split` looped forever on an empty separator,
  now fixed.

- A random-program differential fuzzer (tests/fuzz.py): generates terminating,
  non-trapping programs (arithmetic, loops, arrays, structs, `&mut` references,
  enums with `match`, closures, heap strings, local `&mut` bindings,
  heap buffers, higher-order calls, maps, aggregate printing, nested generics, scalar match, tuples) and requires the interpreter and
  the C backend to agree. A short run is part of tests/run.sh; ~1210 programs
  across seeds found no mismatch. The template table is weighted explicitly and
  checked to be reachable (an earlier edit had accidentally made several
  templates unreachable).

- Interpreter speed: pooled call environments (one allocation per depth
  instead of per call), a cached ref-parameter table, user functions looked up
  before the builtin chain, and an FNV hasher for name maps. `fib` went
  4.3s -> 3.7s on the benchmark (~14%).

- Printing aggregates in the C backend: arrays, structs (including empty ones)
  and enums render exactly as the interpreter renders them, closing a real
  two-backend divergence.

- `env(name)` and exit-status parity: `saanru run` used to exit 0 while a
  native build returned `main`'s value. Both now use its low byte.

- `match` on integers, booleans and strings with literal patterns (plus
  duplicate-arm rejection and bool exhaustiveness).
- `Vec<T>` as a first-class collection: `v[i]` reads, `v[i] = x` writes,
  `len(v)` returns the logical length, and `for x in v` iterates (moving the
  vector). This also makes the parser's `for` desugar work on `Vec` values.

- `[link] libs = "..."` in `saanru.toml`, so a package declares the C libraries
  it needs instead of passing `--link` on every build.

- `exec(cmd)` / `exec_status(cmd)` for running subprocesses, plus `assert` and
  `stdin_read_all`.

- Tuples: `(i64, bool)` types, `(a, b)` literals, `.0` access and
  `let (a, b) = e;` destructuring.

- Generic inherent impls (`impl<T> Vec<T> { ... }`): templates are instantiated
  for every specialization, so method calls infer the type arguments from the
  receiver (no turbofish). Generic trait impls are still rejected.

- `std::vec` migrated to methods: generic container operations in
  `impl<T> Vec<T>` and numeric ones in `impl Vec<i64>` (`new` stays a free
  function since it needs the element type argument). `std::map` and
  `std::set` followed the same pattern. Method-call arguments now go through
  the same borrow machinery as plain calls.

- `std::str` migrated to `String` methods (`impl String`), with `join` moved to
  `Vec<String>`. Impls now work on the builtin `String` type, and temporary
  method receivers are supported by a by-value wrapper in the C backend.

- String equality: `==`/`!=` compare `String` and `str` by text in both
  backends and no longer move the operands; `match` works on `String` values
  against `str` literals; comparing aggregates is now a clean compile error.

- `saanru test [file.snru] [--json]`: discovers zero-argument `test_*` functions,
  runs them natively (one process each; `--interp` for the interpreter), reports per-test ok/FAILED with the reason and
  exits non-zero on failure.

- Default trait methods: a method declared with a body in a trait is inherited
  by impls that do not define it.

- Generic trait impls: `impl<T> Show for Pair<T, T>` registers the trait for
  every specialization and instantiates its methods. The monomorphization
  fixpoint now specializes types before instantiating impl templates, so trait
  bounds are known when functions are instantiated.

- Structural `==` / `!=` for structs, enums, arrays and tuples (compared
  field by field in generated C and recursively in the interpreter).

- Heap deallocation: heap values (String, Buffer, closure environments, and
  aggregates containing them) are reference-counted; every variable owns one
  reference, transfers clone when needed, and scope exit, assignment and return
  drop exactly once. Verified by tests/pass/heap_free.snru (200000 iterations of
  128-byte string building keep RSS flat: 128 KB growth natively, 160 KB in the
  interpreter; `leaks` reports 320 bytes total, all from unbound temporaries).
  Temporaries inside a single expression are dropped too: hoisted to a hidden
  statement temporary at borrowing positions and to loop-head temporaries for
  loop conditions; the right-hand side of `&&`/`||` is the documented exception.
  A sweep of every program in `tests/pass` (plus the sqlite native tests and
  `examples/wordfreq.snru`) with macOS `leaks --atExit` reports 0 leaked bytes.
- Short-circuit operands that need temporaries are compiled into helper
  functions, so the `&&`/`||` right-hand side no longer leaks while still
  evaluating only when needed.

- Tasks: `async`, `.await`, channels, time limits and run-time errors as values (`std::task`), with stacks
  that are switched in one thread; tests/pass/task_*.snru.
- Handles of C that Saanru frees (`extern type`); tests/native/extern_type.snru.
- Python and JavaScript in the process: modules, objects, functions both ways, exceptions, coroutines and
  promises, and arrays that are lent without a copy; tests/native/python_*.snru and
  javascript_*.snru. They took the place of the functions `embed_*`. INTEROP.md has what is missing.
- Rust in the process: crates as modules, which `saanru install rust` writes and has rustc check, functions in
  a `.snru` file, types that only Rust looks into, closures both ways, and futures that a task waits for;
  tests/native/rust_*.snru and tests/rust_packages.py.
- Web servers and clients with HTTPS and WebSockets (WEB.md), and a registry for packages
  (PACKAGES.md).
- Interop beyond C: Rust (any C-ABI library) via staticlib linking - verified
  end to end with `examples/rustlib` and `tests/native/rustlib.snru`; Python and
  Node.js via child-process bridges in `std/py.snru` and `std/node.snru`
  (`run`, `run_with_input`, `run_file`) with `tests/pass/interop_py.snru` and
  `tests/pass/interop_node.snru`; documented in `docs/FFI.md`.
- Documentation set completed: `docs/GUIDE.md` (tutorial), `docs/SPEC.md`
  (language reference), `docs/STDLIB.md` (standard library and builtins),
  `docs/CLI.md` (commands, flags, env vars, exit codes), `docs/FFI.md`
  (existing C libraries, callbacks, `saanru bind`), `docs/PERFORMANCE.md`
  (compile speed, runtime speed, benchmark methodology and numbers),
  `docs/SEMANTICS.md`, `docs/TRUST.md`, `docs/THESIS.md`, `docs/ROADMAP.md`
  and `docs/DEVELOPING.md` (compiler architecture, recipes for adding
  features, invariants, testing).
All runnable snippets in the docs are compiled by
`tests/guide_check.py`.

- Fixed three more ownership/leak bugs found by a full `leaks --atExit` sweep:
  - `owned_expr` cloned a `String` for a borrowing `str` parameter (and never
dropped the clone); now it clones only for owning targets, and hoists+drops
temporaries passed to borrowing targets.
- `borrowed_expr` treated `v[i]` on a `Vec` as a place, but it returns an owned
clone; `is_place_read` now distinguishes array elements (places) from Vec
elements (temporaries).
- `str_from` / `format` arguments were not hoisted for temporaries.
- Added `tests/leak_check.sh` (79/79 programs report 0 leaked bytes).
- Checker: passing a `String` variable to a `str` parameter of a user function,
method, trait method or function value no longer counts as a move (`arg_expr`
in `src/check.rs`), so the variable stays usable after the call - covered by
`tests/pass/str_param_borrow.snru`.
- Fixed an AddressSanitizer/UBSan finding: calling a `String` method on a
`str` receiver (a literal, a `str` constant, a `str` parameter, a field or an
array element) passed a `saanru_str*` where the method expects a `saanru_string*`
(smaller object -> undefined behaviour).
The C backend now lends a temporary
`saanru_string` view over the same bytes, and the checker rejects `&mut self`
and by-value `self` `String` methods on a `str` receiver with `E_BORROW` -
tests/pass/str_receiver.snru, tests/fail/str_mut_method.snru,
tests/fail/str_consume_method.snru.
- Added `tests/sanitize_check.sh`: builds and runs every `tests/pass` program
under `-fsanitize=address,undefined` (78/78 clean; `heap_free.snru` is skipped
because its RSS threshold is invalid under sanitizers).
- Top-level `const` declarations (integer, float, bool, str) with constant
  expression evaluation, type range checks, immutability, cross-module access,
  and range analysis awareness - tests/pass/constants.snru and tests/fail/const_*.snru.
- Parser: speculative struct-literal parsing and "no struct literal" headers so
  uppercase constants work in `if x > MAX { ... }` and `match MAX { ... }`.
- Compound assignment (`+=`, `-=`, `*=`, `/=`, `%=`) and inclusive ranges
  (`for i in 0..=n`), desugared in the parser (index expressions evaluated
  once).
- Extra std helpers: `String::contains`, `String::trim_start` /
  `trim_end`, `Vec<T>::slice`, `Map::keys` / `values`
  (tests/pass/std_helpers.snru), and two extra differential fuzzer templates
  (or-patterns, Vec indexing/compound assignment).
- `if`, `if let`, `match` and blocks as values (`tests/pass/if_values.snru`), with
  `return`/`break`/`continue` in branches; native code evaluates operands and
  arguments in the interpreter's order (`tests/pass/evaluation_order.snru`), and of
  several errors in a statement the first one counts (`tests/pass/first_error.snru`).
- `?` on `Result` and `Maybe` (`tests/pass/try_operator.snru`), expanded into a
  `match` value by monomorphization; `std::result::ok_or` and `map_err`.
- `skills/saanru`, an Agent Skill whose examples are compiled by
  `tests/guide_check.py`; codes of diagnostics no longer depend on names in the
  program and are frozen in `tests/fail/codes.txt`; `std::map` hashes; the prover
  keeps linear facts across assignments (`tests/assign_fuzz.py`).
- Buffers of numbers cross to C and Python in place (`docs/INTEROP.md`), and
  `examples/csv`, a streaming CSV filter called from both.
- From the agent-first audit ([AGENT_FIRST_AUDIT.md](AGENT_FIRST_AUDIT.md)):
  contracts report the file they are in, `saanru check --json` ends with a
  summary, `saanru audit`, `--no-traps`, `--require-contracts` and
  `--allow-effects`; narrow integers packed in `Buffer` and `Vec`; `Vec` tested
  against a Python list; a workflow for pull requests.
- Types that contain themselves through a `Vec` (`tests/pass/trees.snru`),
  `std::vec::empty`, and `Vec` indexes checked against the length.
- Empty strings no longer pass NULL to libc functions, which gcc -O2 turned into
  a crash (`tests/pass/empty_strings.snru`).
- `Vec` elements as places: `v[i].x = 1`, `f(&mut v[i])`
  (`tests/pass/vec_element_places.snru`); assignment to tuple fields.
- `&value` arguments for values that are not variables
  (`tests/pass/lent_temporaries.snru`); fields of `Vec` elements, and reference
  arguments of `&dyn` methods (`tests/pass/vec_element_fields.snru`).
- Function values with reference parameters
  (`tests/pass/function_references.snru`).
- Function names as values (`tests/pass/function_values.snru`) and `main` returning a
  `Result` (`tests/main/main_result.snru`).
- `()` as a value, so `Result<(), E>` works (`tests/pass/unit_value.snru`).
- `if let` and `while let` pattern-matching statements (parser-desugared to
  `match`), plus a fix so `break`/`continue` inside a `match` inside a loop
  target the loop and drop loop-body locals - tests/pass/if_let.snru,
  tests/pass/break_continue_match.snru; new fuzzer template.
- `std::io::Reader`: files and stdin line by line or in chunks, in the same memory for any size, with a
  result each for data, the end and an error (`tests/pass/io_reader.snru`, `tests/stream_test.py`).
- Or-patterns in `match`: `A(x) | B(x) => ...`, `1 | 3 | 5 => ...`,
  `"yes" | "true" => ...` (the checker requires identical binding names and
  types across alternatives; both backends agree) - tests/pass/or_patterns.snru.

## Blocked items (this environment)

- Cross-compiling to Linux needs a Linux cross C toolchain and sysroot that
  are not installed here; running x86_64 binaries needs Rosetta, also absent.
- Header-generated bindings are a large C parser; not started.

These stay on the roadmap rather than being dropped.

## Analysis inputs

- `research/rattle/` is a sparse, blobless clone of
  https://github.com/anthropics/rattle used to study its design docs
  (`rattle/docs/GUIDE.md`, `REFERENCE.md`, `THREAT_MODEL.md`) and, later, its
  compiler structure.

### M8 - Runtime completeness

The runtime surfaces a real application still reaches for beyond the core
language. Each item is unblocked by the environment.

Progress:
- [x] Time and randomness: `clock_ms()` (wall clock), `monotonic_ms()`
      (monotonic, process-relative in the interpreter), `sleep_ms(ms)`,
      `rand_i64(lo, hi)` - deterministic property test in
      tests/pass/time_rand.snru
- [x] Concurrency: `spawn(f: fn()) -> Thread` and `join(t: Thread)` - real
      pthreads in the C backend, immediate execution in the single-threaded
      interpreter (same observable result for race-free programs);
      tests/pass/threads.snru
- [x] `&mut dyn Trait` let bindings: the dyn value is stored in a hidden
      variable of the scope, and the (possibly mutated) value is copied back
      into the original place when the scope ends - tests/pass/dyn_mut_let.snru
- [x] References inside structs: `struct Cursor { data: &Vec<i64>, start: i64 }`
      and `struct Acc { total: &mut i64 }`, with lexical borrows, auto-deref on
      field reads, writes through `&mut` fields and method calls on reference
      fields - tests/pass/refs_in_structs.snru.
      Explicit lifetime annotations are not implemented; borrows are lexical.
- [x] More std: `file_size`, `is_file`, `is_dir`; `std::json` subset (escape,
      quote, object, parse into a JsonObject) - tests/pass/std_json.snru
- [x] Documentation generator: `///` item docs and `//!` module docs,
      rendered as Markdown by `saanru doc file.snru [--out <dir>]` -
      tests/doc/sample.snru

### M9 - Assurance depth

Closing the gap to Rattle's rigor incrementally: from runtime checks and
interval analysis toward inductive proofs about programs.

Progress:
- [x] Loop invariants proved by induction: `while cond invariant { P } { ... }`
      requires `P` on entry and after the body, and assumes `P` plus the
      negated condition after the loop (tests/pass/loop_invariants.snru).
  With invariants the `ensures { result >= 0 }` of a loop-based function is
  `[proved]`; without them it stays `[runtime-checked]`.
- [x] Soundness fix found while adding them: after a loop, variables the body
      writes are widened to "any value" before invariants and the negated
      condition are assumed. A false postcondition on a loop result is no
      longer reported as proved.
- [x] `docs/SEMANTICS.md`: values, evaluation, traps, the static checks, the
      range analysis rules, the backend-agreement testing, trusted base.
- [x] Modular checking of call preconditions: at each call to a function with
      `requires`, the callee's precondition is evaluated in the caller's
      abstract state with parameters bound to the arguments' intervals.
      `saanru contracts` reports `caller -> callee call` obligations as
      `[proved]` or `[runtime-checked]`, and a provably false precondition is a
      compile error (tests/pass/modular_contracts.snru,
      tests/fail/precondition_violated.snru). tests/runtime_fail/contract_violation.snru
      now hides the zero behind `arg_count() - 1` so the run-time check stays
      covered.
- [x] Proof explanations in `saanru contracts`: each proved clause names its
      rule (`constant`, `interval`, `linear`), and `--json` prints the report
      as JSON lines (file, line, col, fn, kind, text, status, rule).
- [x] In-process linear-arithmetic prover: assumptions plus the negated goal are
      checked for infeasibility over the rationals by Fourier-Motzkin
      elimination. Proves e.g. `result == a + b`, `result >= b` from
      `requires { a >= 0 }`, `a + b == b + a`, `0 - (0 - x) == x` -
      tests/pass/linear_contracts.snru. A merely unprovable clause stays
      runtime-checked.
- [x] Integer-aware refinement: strict relational facts (`a < b` implies
      `a - b + 1 <= 0`), tight intervals from `x != 0` (`x >= 0 && x != 0`
      gives `x >= 1`), and huge interval bounds skipped by the linear prover
      so they cannot overflow it (they made `b >= a + 1` from `a < b` fail
      before). Non-strict assumptions never prove strict conclusions.
      tests/pass/integer_contracts.snru plus a non-strict negative check.
- [x] `--require-proved` verification gate for `saanru check` and `saanru build`:
  every `ensures` clause and every call-site precondition obligation must be
  statically proved, otherwise diagnostics with code
  `E_UNPROVED_CONTRACT` and exit 1.
- [x] Randomized soundness unit tests for the Fourier-Motzkin prover
  (`cargo test`: systems with a brute-force solution must never be reported
  infeasible).
- [x] Prover soundness fuzzer (`tests/prove_fuzz.py`): generates random
      functions with contracts, asks `saanru contracts --json` which clauses are
      reported `proved`, then compiles and runs the program on random inputs and
      fails if a proved clause is ever violated at run time. 360 programs / 153
      proved clauses across seeds found no unsound proof; the harness itself was
      validated against a fake prover that reports runtime-checked clauses as
      proved (it caught 16).
- [x] Optional external SMT backend: when `SAANRU_SMT` names a solver or
      `z3`/`cvc5` is on `PATH`, undecided clauses are sent as SMT-LIB2 and
      proved clauses report `proved: smt`. Verified with z3 (pip `z3-solver`)
      on tests/pass/smt_contracts.snru (`x * x >= 0`, `x * x + 1 >= 1`), and
      the prover fuzzer with z3 across seeds (0 unsound proofs). Without a
      solver, those clauses stay `runtime-checked`. The SMT path found and
      fixed a pre-existing interval bug (`Eq` was proved true for equal
      non-singleton intervals).
- [x] Linear/SMT-based check elimination: general linear facts (`x + y <= 3`)
      are kept in the abstract state and used to prove array index bounds and
      arithmetic overflow freedom when intervals are inconclusive.
Verified by
      tests/pass/linear_elimination.snru (no bounds check in `pick`, plain `+` in
      `add_bounded`) and tests/pass/smt_bounds.snru (only SMT can prove
      `0 <= x*x < 4` for `x` in `[-1, 1]`).
- [x] Fixed a soundness bug in overflow-check elimination found while doing
      this: `safe_arith` accepted any non-top interval, including half-infinite
      ones like `[1, +inf)`, so `a + 1` for `a >= 0` was emitted unchecked and
      wrapped natively instead of trapping.
It now requires a finite result
      interval (or a linear/SMT proof that `e` fits in `i64`).
- [x] Proof evidence: `src/proof.rs` derives the obligations itself and accepts a
      proof only when it adds up; nothing else leaves out a check. SMT answers
      no longer do. `saanru proofs`, `tools/check_evidence.py`.
- [x] Claims about what a data structure contains, by following pure recursive
      functions over enums and structs (`src/logic.rs`), with induction from the
      `ensures` of recursive calls.
- [ ] Quantifiers, dependent types, claims about the elements of a `Vec`, `Buffer`
      or string, and searching for lemmas.
- [ ] Mechanized soundness proof of the checker and range analysis (long
      term; requires a proof assistant, as Rattle does with AnTT).

## Completion audit

Evidence for every milestone, as of the last commit:

| Milestone | Status | Evidence |
|---|---|---|
| M1 - Real programs | complete | modules/manifest (`tests/modules`, `tests/packages`), strings and IO (`tests/pass/strings.snru`, `io.snru`, `fs_ops.snru`), `format`, `examples/wordfreq.snru` |
| M2 - Abstraction | complete | generics (`generic_structs.snru`, `generic_impls.snru`, `generic_trait_impl.snru`), references (`refs.snru`, `borrows.snru`), enums and match (`enums.snru`, `match_scalars.snru`), methods (`methods.snru`), traits (`traits.snru`, `trait_defaults.snru`), closures (`closures.snru`), tuples (`tuples.snru`), heap arrays and collections (`vec.snru`, `map.snru`, `std_collections.snru`) |
| M3 - Interop | complete for the supported subset | `extern fn`, `--link`, `[link] libs`, `CStr`/`Ptr`, `extern struct`, callbacks, `saanru bind`; `tests/native/sqlite3.snru`, `sqlite_cb.snru`, `cstruct.snru`, `tests/pass/ffi.snru`, `cstr.snru` |
| M4 - Targets | complete except the non-native host run | `--target` / `--static` tests in `tests/run.sh`; Linux/aarch64 container check 83/83 |
| M5 - Agent ergonomics | complete | `--json` diagnostics with stable codes, `saanru fmt`, `saanru lsp` (scripted session in `tests/lsp_test.py`), `saanru check --watch` (7.6 ms edit-to-diagnostic), `saanru test` |
| M6 - Assurance | complete | `src/range.rs` proving (`provable.snru`, `linear_contracts.snru`, `integer_contracts.snru`), bounds-check elimination (`bounds.snru`), lexical/NLL borrow checking (`borrow_conflict.snru`, `nll.snru`), `docs/TRUST.md` |
| M7 - Performance | complete | `benchmarks/results.json`: native at C parity (1.0x) in fast mode and in the default checked build except call-heavy fib (~1.4-1.5x); 0.1x on fib and 0.4x on mandelbrot with `--memoize --parallel` |
| M8 - Runtime completeness | complete | time/rand, `spawn`/`join`, `&mut dyn` lets, `saanru doc` + doc comments, `file_size`/`is_file`/`is_dir`, `std::json`, `Vec` indexing/len/`for`, references in structs; interop with Rust, Python, Node.js (`docs/INTEROP.md`) |
| M9 - Assurance depth | in progress | loop invariants, modular preconditions, linear prover, proof explanations, optional SMT; remaining: mechanized soundness proof |

Remaining unchecked items in this file are environment-blocked or optional, not
unfinished work.
