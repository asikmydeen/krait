# Krait command line reference

`krait` is a single binary. Native builds use a C compiler. Optional
device backends also require the platform SDK and a compatible device.
See [compute](COMPUTE.md), [project laws](LAWS.md), [agent edits](AGENT_EDITS.md)
and [offline locks](LOCK.md) for their flags and examples.

```
krait help                              show the usage message
krait version                           print the version (krait 0.2.3)
krait compute FILE --map NAME -o FILE   compile an independent data-parallel map
krait laws LAWS.kr --require NAME       verify project claims
krait agent symbols FILE                inspect editable symbols
krait lock [FILE] [--verify]            generate or verify an offline input manifest

krait new <dir>                       create a package (krait.toml + src/main.kr)
krait install [<package>...] [--offline]   install the packages of krait.toml, or add some to it
krait install npm|pypi|rust [<package>] [--features <a,b>] [--no-default-features] [--offline]
                                        only packages of JavaScript, Python or Rust
krait remove <package>... [--offline]
krait update [<package>...] [--offline]
krait search [<text>] [--json] [--offline]
krait publish [--dry-run] [--registry <location>] [--offline]
krait run [<file.kr>] [--no-check] [--json] [--interp] [--stats] [--link <lib>] [--cc-flags "<flags>"]
                  [<argument>...] [-- <argument>...]
krait build [<file.kr>] [-o <output>] [--no-check] [--emit-c <path>]
                  [--opt-level <0|1|2|3|s>] [--native] [--lto] [--cc-flags "<flags>"]
                  [--memoize] [--parallel] [--gpu <fn,fn>] [--link <lib>]
                  [--target <triple>] [--static] [--require-proved]
krait check [<file.kr>] [--json] [--require-proved] [--require-contracts] [--no-traps] [--allow-effects <list>]
                  [--watch] [--max-checks <n>] [--lib]
krait audit [<file.kr>] [--json] [--lib]
krait contracts [<file.kr>] [--json] [--lib]
krait proofs [<file.kr>] [--json] [--lib] [-o <evidence.json>]
krait proofs [<file.kr>] --verify <evidence.json>
krait fmt <file.kr> [--write]
krait doc <file.kr> [--out <dir>]
krait bind <header.h> [--only a,b] [--out file.kr] [--cc-flags "<flags>"]
krait test [<file.kr>] [--json] [--interp] [--link <lib>] [--cc-flags "<flags>"]
krait lsp [--stdio]                   start the language server on stdio
```

## Choosing the file

The ordinary build, check, run and test commands accept an optional source
file. Compute and agent queries require an explicit path. Laws defaults to
LAWS.kr. Lock also accepts a package directory.

- If a file is given, it is compiled together with every module it reaches.
- If no file is given, `krait` searches upward from the current directory for
  `krait.toml` and uses its `entry` (`src/main.kr` by default). In such a folder
  `krait run -- one two` has no file either: all that follows `--` is for the program.

Relative paths in `mod` declarations are resolved against the file's
directory, then the working directory, then the dependencies in `krait.toml`,
then `KRAIT_PATH`, then the standard library built into `krait`. The files of a
dependency skip the working directory and have dependencies of their own.

`krait guide` prints the language on one page ([AGENT.md](AGENT.md)), and
`krait guide TOPIC...` the pages in [guide](guide): `vec`, `string`, `map`, `set`, `io`, `async`, `ffi`
(calling C), `lib` (a library for C and Python), `registry` (`json`, `csv` and other packages), `packages`
(of Python, npm and Rust), `contracts`, `gpu` and `compute`. It lists them when there is no such topic.

### Installing foreign packages

`krait install npm lodash@4.17.21`, `krait install pypi 'packaging==24.2'` and
`krait install rust 'libm@=0.2.15'` invoke npm, pip and Cargo in the project.
`python` and `python-pypi` also select PyPI, `node` and `nodejs` select npm, and
`cargo` selects Rust. Each command takes one package spec. Local npm directories
or tarballs, wheels and Cargo library directories are resolved from the caller's directory.
Use `./dir` or `../dir` for a local directory.

`krait install rust` also writes a module of Krait for each crate, `.krait/rust/libm/mod.kr`, which
`use rust::libm;` finds ([INTEROP.md](INTEROP.md#crates)).

What these commands install is in `.krait/`, `interop/npm/node_modules/` and `interop/rust/target/`. They
write a `.gitignore` for each, unless there is one in that folder.

For a crate, `--features a,b` turns features on and `--no-default-features` turns the default
ones off, as in `krait install rust tokio --features rt,net --no-default-features`. For anything else
they are an error. `krait install rust serde` always adds the feature `derive`, with which
structs of Krait are read and written, and says so.

The nearest `krait.toml` determines the project. For a standalone source, install
beside its entry file. `krait install` restores every ecosystem recorded under
`interop/`, after the packages of Krait. Supply just an ecosystem, as in `krait install npm`, to
restore one. With `--offline` the first leaves these packages out and prints a note. The second
then uses the caches of npm and Cargo, and for Python only what is installed already or in the
folders of `PIP_FIND_LINKS`.
Source checking and formatting work without the other languages. [INTEROP.md](INTEROP.md) has how to
use the packages.

## Flags

A command refuses what it does not know, with exit status 1, before it does anything:
a flag it does not have, a flag whose value is missing, a second file, and a flag that
does nothing without another one.

```
$ krait check f.kr --no-trap
error: unknown flag `--no-trap`; did you mean `--no-traps`?
```

With `--json` that is an object like any other diagnostic, with `phase` `usage`, code
`E_USAGE`, an empty `file` and `line` 0.

Everything after `--` is no flag. `krait run` and `krait test` hand it to the program,
together with the other arguments after the file: `krait run f.kr one -5 -- --json two`
gives it `one`, `-5`, `--json` and `two`. `--help` after a command prints the usage message.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | compile error (lexing, parsing, checking, monomorphization, codegen), failed tests, a rejected build, or flags that are refused |
| 2 | usage error (unknown command, no file, unknown effect), or a run-time error in `krait run` (bounds, overflow, division by zero, contract violation, assertion, stack depth, unsupported operation) |
| 3 | internal error (interpreter thread panicked) |
| 141 | nobody reads the output any more, as after `krait guide \| head -1`. A shell shows the same for a native program, which SIGPIPE ends |

For `krait run`, a successful program exits with `main`'s integer return value
(low byte) when `main` returns an integer, or 0 otherwise. When `main` returns an
`Err`, it prints `error: ...` to stderr and exits with 1. A successful native
build behaves the same way.

## Commands

### `krait new <dir>`

Creates a package in `<dir>`:

- `krait.toml` with `[package] name` (the directory name), `version = "0.1.0"`,
  `entry = "src/main.kr"`;
- `src/main.kr` with a `main` that prints `hello from <name>`.

Refuses to overwrite an existing `krait.toml`.

### `krait install`, `remove`, `update`, `search` and `publish`

These are about packages, and [PACKAGES.md](PACKAGES.md) explains them. They work in every
folder of a project. When something fails they exit with 1, and `krait.toml`, `packages.lock` and
the files under `interop/` are as they were.

- `krait install` installs what `packages.lock` has, or chooses versions and writes it.
  `krait install router`, `router@">=1.2, <2"`, `../folder`, `https://host/x.git` and
  `https://host/x.git#tag` add a package to `[dependencies]` first. What the packages need of
  npm, PyPI and crates.io is added to the files under `interop/`
  ([PACKAGES.md](PACKAGES.md#packages-of-python-nodejs-and-rust)). Without a name, everything that is
  listed there is installed as well.
- `krait remove <package>...` takes packages out of `[dependencies]`, and removes what nobody
  needs any more, also of npm, PyPI and crates.io.
- `krait update [<package>...]` takes the newest versions that `krait.toml` allows.
- `krait search [<text>]` lists name, newest version and description of the packages that have
  all words of the text. `--json` prints an object for each.
- `krait publish` checks the package, lists its files and adds it to the registry, or to the
  one in `--registry`. `--dry-run` writes nothing.

`--offline` uses only what is in the cache. The first three print one line for each package
that is not as it was, and one for each of npm, PyPI and crates.io.

### `krait run [<file.kr>] [--no-check] [--json] [--interp] [--stats] [--link <lib>] [--cc-flags "<flags>"]`

Runs the program as native code. The first run compiles it with `$CC` (default
`cc`, `-O2`), which costs roughly 0.1 s for a small program; later runs reuse the
binary until the program, a module it uses, the compiler or Krait changes.
All checks stay on, and run-time errors read the same as the interpreter's.
Flags:

- `--interp` - use the interpreter, the language's reference semantics. Good
  for a very short program that runs once; much slower for real work.
- `--no-check` - skip run-time contract checks (`requires`/`ensures`). Bounds
  and overflow stay checked, unlike in `krait build --no-check`.
- `--link`, `--cc-flags` - as for `krait build`. A program with linked
  libraries (also from `krait.toml`) is compiled on every run, because a
  library can change without the program changing.
- `--stats` - print `stats: <calls> calls, <checks> contract checks, <ms> ms`
  on stderr. Only the interpreter counts, so this implies `--interp`.
- `--json` - report run-time errors as a JSON object instead of text.

Reads input for `read_line()` and `stdin_read_all()` from stdin, and passes
the arguments after the file to the program (`arg(0)` is the script path under
`krait run` and the executable path in a native build; `arg(1)` is the first
user argument in both). Arguments that look like flags go after `--`.

When there is no C compiler, when it fails, when the cache cannot be written, and
always on Windows, the interpreter runs the program. It is slower, so one line on
stderr says so and why, for example ``note: using the interpreter: `CC` names one
program, and there is none called `cc -O1`; flags go in --cc-flags``. With `--json` the
line is `{"event":"note","message":"..."}`. A program that calls C functions the
interpreter does not have stops with exit status 1 instead.

Differences from `--interp`: `spawn` starts real threads; recursion is limited
by a 256 MB stack rather than 20000 calls, and a stack overflow is reported
without its line. Programs that declare `extern fn` run on the system's normal
main thread and stack, which some C libraries require.

The cache is `~/Library/Caches/krait` on macOS and `~/.cache/krait` elsewhere
(`$XDG_CACHE_HOME/krait` when that is set); `KRAIT_CACHE` names another
directory. It keeps the 200 most recently used programs, and deleting it is
always safe.

### `krait build [<file.kr>] [-o <output>] [--emit-c <path>] [--opt-level <0|1|2|3|s>] [--native] [--lto] [--cc-flags "<flags>"] [--no-check] [--memoize] [--parallel] [--gpu <fn,fn>] [--link <lib>] [--target <triple>] [--static] [--json]`

Generates C11, compiles it with the C compiler and links a native executable.
Prints `built <output>` on success. Without `-o` the program has the name of the package
in `krait.toml`, or that of the file if one is given.

| Flag | Effect |
|---|---|
| `-o <output>` | output executable path |
| `--emit-c <path>` | keep the generated C at this path; with `--gpu` on macOS, `x.c` comes with `x.metal.m`. Without the flag nothing but the output is left, and no other file next to it is touched |
| `--opt-level <0..3|s>` | passed as `-O<level>` to the C compiler (default `2`) |
| `--native` | add `-march=native` |
| `--lto` | add `-flto` |
| `--cc-flags "<flags>"` | extra flags, split on whitespace. They come after those of Krait, so they win over them |
| `--no-check` | remove contract and overflow checks and the bounds checks of arrays, and add `-fwrapv` (overflow wraps). An index outside an array becomes undefined behaviour. Division by zero and the bounds of `Vec` and `Buffer` are still checked |
| `--memoize` | cache pure, self-recursive, integer-parameter functions (purity is provable because Krait has no global mutable state) |
| `--parallel` | run provably independent `while` loops and recursive calls on several threads (count from `KRAIT_THREADS`, default online CPUs, max 64; loops under 64 iterations run serially) |
| `--gpu <fn,fn>` | run these functions, recursion included, on the Apple GPU when they have enough to do; see [GPU.md](GPU.md) |
| `--lib` | build a shared library with a C header and a Python module instead of a program; see [INTEROP.md](INTEROP.md) |
| `--strict-exports` | with `--lib`: fail when a function of the file cannot be exported |
| `--link <lib>` | add `-l<lib>` (repeatable); `[link] libs` in `krait.toml` adds more |
| `--target <triple>` | select the target: `aarch64-apple-darwin` / `arm64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` |
| `--static` | add `-static` (Linux targets) |
| `--json` | report codegen errors as JSON |

The generated C defines `_DEFAULT_SOURCE` and `_POSIX_C_SOURCE` on non-Apple
platforms.

### `krait check [<file.kr>] [--json]`

Parses, resolves modules, monomorphizes and type/borrow/contract-checks the
program. Prints `<file>: ok` on success.

These flags, which `krait build` takes too, demand more. Breaking one is an
error with the code shown, and the exit code is 1:

| Flag | Demands | Code |
|---|---|---|
| `--require-proved` | every `ensures`, and every `requires` at a call, is proved. A program without contracts passes | `E_UNPROVED_CONTRACT` |
| `--require-contracts` | every function of the program has an `ensures`, except `main` and tests | `E_MISSING_CONTRACT` |
| `--no-traps` | no place is left where the program may stop with a run-time error | `E_UNPROVED_TRAP` |
| `--allow-effects <list>` | the program has only the listed effects, or `none`: `print`, `input`, `files`, `network`, `env`, `process`, `threads`, `time`, `extern`, `python`, `javascript` | `E_EFFECT` |

With any of them, `check` also prints how much the result covers. None shows
that a program ends, that memory suffices, that `extern` functions and the code of other languages behave, or
that a contract says what you meant. See `krait audit`.

With `--json`, each diagnostic is one JSON object on stdout:

```json
{"file":"tests/fail/move_error.kr","line":6,"col":13,"phase":"check","code":"E_MOVED_VALUE","message":"use of moved value `a`; it was given away at line 5, column 13: lend it there with `&a`, or give away `a.clone()`","hint":"it was given away at line 5, column 13: lend it there with `&a`, or give away `a.clone()`"}
```

After success, or when only a flag above was broken, the last line is a summary:

```json
{"event":"summary","schema":1,"file":"f.kr","status":"ok","contracts":{"proved":1,"unproved":0,"assumed":0},"functions":1,"with_ensures":1}
```

`status` is `ok` or `rejected`. `assumed` counts `requires` clauses, which
callers must satisfy. `functions` leaves out `main`, tests and the standard
library. `traps` and `effects` are there when they were looked for. `schema`
changes when the meaning of these fields does.

Fields of a diagnostic: `file`, `line`, `col` (1-based), `phase` (`load`, `mono`, `check`,
`codegen`, `runtime`, `usage`), `code` (stable diagnostic code), `message`, and `hint`
when the message suggests a fix. `file` is the module the problem is in.

Diagnostic codes: `E_MOVED_VALUE`, `E_TYPE_MISMATCH`, `E_NOT_EXHAUSTIVE`,
`E_BORROW`, `E_IMMUTABLE`, `E_LITERAL_RANGE`, `E_UNKNOWN_NAME`, `E_DUPLICATE`,
`E_ARITY`, `E_CANNOT_INFER`, `E_THREAD`, `E_CONTRACT`,
`E_SYNTAX`, `E_UNRESOLVED`, `E_UNSUPPORTED`, `E_UNPROVED_CONTRACT`,
`E_UNPROVED_TRAP`, `E_MISSING_CONTRACT`, `E_EFFECT`, `E_LOAD`, `E_MONO`,
`E_CHECK`, `E_CODEGEN`, `E_USAGE` (see [Flags](#flags)), and run-time codes `E_RUNTIME_TYPE`,
`E_RUNTIME_BOUNDS`, `E_RUNTIME_DIV_ZERO`, `E_RUNTIME_OVERFLOW`,
`E_RUNTIME_CONTRACT`, `E_RUNTIME_STACK`, `E_RUNTIME_DEADLOCK`, `E_RUNTIME_PYTHON`,
`E_RUNTIME_JAVASCRIPT`, `E_RUNTIME_RUST`, `E_RUNTIME_UNSUPPORTED`.

### `krait check --watch [<file.kr>] [--max-checks N] [--json]`

Checks again whenever something the check looked at changes: the file, its modules, a
place where a missing module could appear, `krait.toml`. Each check does what `krait
check` does with the same options, `--no-traps`, `--allow-effects`, `--require-proved`
and `--require-contracts` included, and prints the same on stdout. On stderr:

```
[krait watch] checked file.kr in 0.08 ms (ok)
[krait watch] edit-to-diagnostic: 7.57 ms
```

`--max-checks N` exits after N checks, with the status of the last one.

### `krait contracts [<file.kr>] [--json]`

Prints every contract clause and whether it was discharged statically:

```
file.kr:3:22  add      ensures      result == a + b  [proved: linear]
file.kr:4:22  add      ensures      result >= b  [proved: linear]
file.kr:24:22  not_proved ensures      result >= 1  [runtime-checked]
file.kr:10:23  scale -> checked_div call         b > 0  [proved: interval]
```

`proved: constant` means the clause is the constant `true`; `proved: interval`
means the interval analysis, path refinement and loop invariants sufficed;
`proved: linear` means the Fourier-Motzkin linear prover was needed; `proved:
smt` means the optional external SMT solver proved it (see `KRAIT_SMT`); call
lines are preconditions checked at a call site. `[runtime-checked]` means the clause
is checked when the program runs. With `--json`, one object per clause:

```json
{"file":"tests/pass/modular_contracts.kr","line":10,"col":23,"fn":"scale -> checked_div","kind":"call","text":"b > 0","status":"proved","rule":"interval","role":"obligation","id":"call-1f0e…"}
```

`file` is the module the clause is in. `role` is `assumption` for a `requires`
on a declaration and `obligation` for everything else. A program without
contracts prints nothing.

### `krait proofs [<file.kr>] [--json] [-o <evidence.json>] [--verify <evidence.json>]`

Lists what the proof checker had to decide: contracts, invariants, indexes into
arrays, and integer arithmetic. Each obligation has a stable ID, which is the `id` of
`krait contracts --json`, and each proof the facts it rests on:

```
clamp
  clamp.kr:3  ensures  result >= lo  [proved] ensures-f180e605ea96e264
      shows lo <= x
      from  lo <= x  (branch, clamp.kr:6)
```

An `[unproved]` one is checked while the program runs. The ID stays the same when the
code around it changes: it is made from the names of the function and callee, the
text, and the number of equal ones before it in the function.

`-o` writes the evidence to a file and `--json` prints it. `--verify` derives the
obligations from the program again and takes every proof from the file; it exits 1 if
one does not hold, or if the file is not about this program.
`tools/check_evidence.py` checks the same file without the compiler. What either of
them shows is described in [TRUST.md](TRUST.md).

### `krait audit [<file.kr>] [--json]`

Lists every place where the program may stop with a run-time error, and every
function with an effect outside the program's memory:

```
f.kr:4:204  main  may stop: division by zero
f.kr:4:1  main  effect: print (stdout)
```

It covers every function of the program and what they use of the standard
library; generic functions only as they are used. It reads the generated C, so
a check that code generation could not leave out is always listed. Kinds of
errors: `bounds`, `overflow`, `division by zero`, `contract`, `type`,
`unsupported`, `deadlock` (every task may wait for another), `python` and `javascript` (an
exception), and `stack` (the function may call itself). A proved `ensures` is
not listed, although it is still checked. A `requires` is listed at the calls
that are not proved to satisfy it.

With `--json`, each line is an object with `event` `trap` (`file`, `line`,
`col`, `fn`, `kind`) or `effect` (`file`, `line`, `col`, `fn`, `effect`,
`through`), and the last is the summary described under `krait check`.

### `krait fmt <file.kr> [--write]`

Prints the formatted program to stdout; with `--write`, rewrites the file in place. It
sets indentation, spaces and the commas at the ends of lines. Line breaks, comments and
parentheses stay as they are, and so do blank lines, of several in a row one. Formatting
twice gives the same as once, and the program stays the same: if it would not, nothing is
written.

### `krait doc <file.kr> [--out <dir>]`

Renders Markdown documentation from `///` item comments and `//!` module
comments: module docs, then structs, enums, traits, functions and impl blocks
with signatures. `--out <dir>` writes `<dir>/<stem>.md` and prints
`wrote <path>`.

### `krait bind <header.h> [--only a,b] [--out file.kr] [--cc-flags "<flags>"]`

Writes `extern fn` declarations for the functions that a C header declares, and an
`extern struct` for each struct they need. The header is a file, or a name such as
`zlib.h` that the C compiler finds. Functions with no counterpart in Krait are listed at
the end with the reason. The summary goes to stderr:

```
20 function(s) bound, 4 left out
```

`--only a,b` restricts to named functions; `--out file.kr` writes the result; `--cc-flags`
is for the C compiler, which reads the header first. [FFI.md](FFI.md) says how the types
map.

### `krait test [<file.kr>] [--json] [--interp]`

Runs every zero-argument function whose name starts with `test_` (in the root
module or any module) as cached native code, like `krait run`; `--interp`, or a
machine without a C compiler, runs them in the interpreter. A test passes when
it returns `true` or `()`, fails when it returns `false` or hits a run-time
error (such as a failing `assert`). Natively each test is its own process, so
one that crashes does not stop the rest. A failure names its place
(`--> file:line:col`). Test files need no `main`.

```
test test_add ... ok
test test_assert ... ok
3 test(s), 0 failed
```

Exits 1 if anything failed. With `--json`, one object per test plus a summary
`{"tests": N, "failed": M}`. A failed test also has `code`, `file`, `line` and
`col` when a run-time error stopped it.

### `krait lsp`

Speaks the Language Server Protocol over stdio: `initialize`, full document
sync (`didOpen`/`didChange`/`didClose`), `publishDiagnostics`, `hover`
(signature of the declaration under the cursor), `goToDefinition` (declaration
location for top-level items), `shutdown`, `exit`. Positions are 0-based LSP
positions with characters counted as chars.

## Environment variables

| Variable | Used by | Meaning |
|---|---|---|
| `CC` | `build`, `run`, `test`, `bind`, `compute`, `lock` | the C compiler (default `cc`): the name or path of one program, without flags. Flags go in `--cc-flags`; with some in `CC`, `build` fails and `run` interprets, and both say so. When there is no C compiler, the message says how to install one on this system |
| `KRAIT_PATH` | all commands | colon-separated module roots searched after the file's directory, the working directory and manifest dependencies |
| `KRAIT_PYTHON` | `run`, `build`, `test`, `install` | selects the interpreter and its packages for a build. A new project environment is created with this Python. With it unset, a build uses `.krait/python`, then `python3` on `PATH` |
| `KRAIT_LIBPYTHON` | programs that use Python | the library of Python (`libpython3.x.so`, `.dylib`) to open instead of the one that was found at the build |
| `KRAIT_NODE` | `run`, `build`, `test`, and programs that use JavaScript | the `node` to use. Else it is `node` on `PATH` |
| `KRAIT_REGISTRY` | `install`, `update`, `search`, `publish` | the registry: a folder, or the address of a git repository with `#folder`. It comes before `[registry] url` in `krait.toml` |
| `KRAIT_OFFLINE` | the same | `1` is `--offline` |
| `KRAIT_CACHE` | `run`, `test`, and the commands for packages | the folder for programs that were built and packages that were fetched |
| `KRAIT_THREADS` | `build --parallel` | number of worker threads (clamped to 1..=64) |
| `KRAIT_OPENSSL` | programs that use `std::tls` or `https://` | folder with `libssl` and `libcrypto` to use instead of those that are found, see [WEB.md](WEB.md#https) |
| `KRAIT_SMT` | `check`, `contracts`, `run`, `build`, `test` | path to an SMT solver executable (e.g. `z3`) used as an optional proving backend. If unset, `z3` or `cvc5` on `PATH` is used when present; with no solver, clauses it would decide stay `runtime-checked`. It is asked about claims that are open without it, for up to 3 seconds each |

## The generated C file

`krait build --emit-c out.c` writes the generated C11. It is portable C11 with
POSIX calls guarded by `_POSIX_C_SOURCE` on non-Apple platforms. It includes
the Krait runtime (refcounted strings and buffers, checked arithmetic,
threading, file I/O, formatting) and one `static` C function per Krait function
named `krait_f_<mangled name>`, with names mangled injectively (`::` and
punctuation become `_<hex>_`). User types are `krait_s_<mangled>`; enums are a
tag enum `krait_tag_<mangled>` plus a tagged union struct; `dyn Trait` is a
closed-world tagged union `krait_dyn_<mangled>`.

## Exit status of `krait` itself with `--json`

Diagnostics go to stdout (JSON lines) while `krait check`/`build`/`run` still
exit 1 (compile error) or 2 (run-time error) as described above.
