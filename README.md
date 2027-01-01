# Krait

A fast-compiling systems language with checkable contracts.

Krait is a Rust-flavoured language whose functions can state `requires` and
`ensures` contracts. The compiler reports, for every contract, whether it was
discharged statically (and by which rule) or will be checked at run time, and
the interpreter enforces the rest at every call boundary.

```krait
fn abs(x: i64) -> i64
    requires { true }
    ensures { result >= 0 }
{
    if x < 0 {
        return -x;
    }
    return x;
}

fn main() {
    println(abs(-7));
}
```

## Install

```sh
# macOS and Linux
curl -fsSL https://raw.githubusercontent.com/asikmydeen/krait/main/install.sh | sh
```

```powershell
# Windows (PowerShell)
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://raw.githubusercontent.com/asikmydeen/krait/main/install.ps1 | iex"
```

Both installers download the prebuilt `krait` compiler for your platform from
[GitHub Releases](https://github.com/asikmydeen/krait/releases) (verifying its
SHA-256), add the install directory to your PATH, and fall back to building
from source with Cargo when no prebuilt binary is available.
See [docs/INSTALL.md](docs/INSTALL.md) for every option (`--dir`, `--version`,
`--from-source`, `--no-modify-path`, ...) and the supported targets.

Native programs need a C compiler on your machine, such as `clang` or `gcc`. Without one,
and always on Windows, `krait run` uses the interpreter, which is much slower.

## Quick start

```sh
krait new hello && cd hello    # a package, with src/main.kr
krait run                      # compiles it once, then runs that program
krait test                     # runs every `fn test_*()`
krait build && ./hello         # an optimized program of its own
krait guide                    # the language on one page
```

In a checkout of this repository:

```sh
cargo build --release
./target/release/krait run tests/pass/features.kr              # run it (cached native build; --interp interprets)
./target/release/krait build tests/pass/features.kr -o /tmp/features   # native via C
./target/release/krait contracts tests/pass/features.kr        # what is proved vs checked
./target/release/krait check tests/pass/features.kr            # type/borrow/contract check
./target/release/krait new demo && cd demo && ../target/release/krait run
```

## Build an app

With a compiler built from this checkout, create a working notebook with a keyboard-accessible input, a list and a headless test.

```sh
krait new --ui notebook
cd notebook
krait test
krait run
krait bundle
```

| Where it runs | How to build it |
|---|---|
| macOS and Linux desktop | `krait run` opens the native window. `krait bundle` produces a macOS app or Linux archive. |
| Browser, including Chrome on Android and Edge on Windows | With a WASI SDK, `krait bundle --target web` produces an installable offline web app. Serve `dist/web` over HTTPS or localhost. |
| Windows x64 desktop | `krait bundle --target windows-x64` uses a .NET 10 SDK and WASI SDK. The app opens a WinForms window with Edge WebView2. |
| Android APK | `krait bundle --target android` packages the app in an Android WebView. It requires a JDK, Android SDK and WASI SDK. |
| iPhone or iPad simulator | On macOS with Xcode and a WASI SDK, `krait bundle --target ios-simulator` packages the page in UIKit and WebKit for iOS 27+. |
| Unix terminal | Build `examples/picker` to search newline-delimited records, select with the keyboard or use its filter in a pipe. |

![Fieldnotes on macOS showing the recording library and the selected Birch grove recording](docs/images/fieldnotes.webp)

The **Fieldnotes** gallery uses the same fuzzy matcher in a command palette and a searchable, virtualized table of 10,000 recordings. Its replay checks which record was selected against a Blood implementation. [Run Fieldnotes](examples/ui/gallery) · [UI kit](registry/ui_kit/0.1.0) · [Terminal picker](examples/picker) · [Gallery comparison](benchmarks/ui/gallery_trace) · [Blood rewrite results and platform coverage](docs/BLOOD_UI_AND_REWRITES.md)

## What it can do today

- **Language**: functions, `struct`s, `enum`s with payloads and `match`
  (variant, literal, wildcard and or-patterns), generics (functions, structs,
  enums, inherent and trait impls), traits with default methods and bounds,
  closures, tuples, fixed-size arrays, heap `Buffer<T>`/`Vec<T>`, reference
  parameters (`&T`, `&mut T`) with lexical + NLL borrow checking, references
  in struct fields, `dyn Trait` objects (`&dyn Trait`, `&mut dyn Trait`),
  `for i in 0..n` and `for x in v`, `if let` / `while let`, compound assignment,
  structural equality, `String`/`str`,
  modules and packages (`krait.toml` with path dependencies and `[link]`),
  contracts (`requires`/`ensures`) with loop invariants.
- **Heap memory**: reference-counted, deterministically dropped at scope exit,
  on assignment and on return, including expression temporaries.
- **Backends**: a tree-walking interpreter (the reference semantics) and a C11
  code generator producing native binaries. `krait run` builds a program once
  and reuses the binary until its source changes. Both must print identical output;
  ~1000+ random programs are fuzzed against each other.
- **Optimizations**: bounds-check and overflow-check elimination from proved
  ranges; `--memoize` (purity-driven memoization of recursive functions) and
  `--parallel` (automatic parallelization of provably independent loops and
  recursive calls), `--gpu f` (recursion on the Apple GPU, [docs/GPU.md](docs/GPU.md)) - the
  semantic optimizations a C compiler cannot do.
- **Assurance**: static contract proving (interval analysis, loop invariants,
  modular preconditions, Fourier-Motzkin linear prover), `[proved: constant|
interval|linear]` reports, `--json` diagnostics with stable codes.
- **Tooling**: `krait fmt`, `krait lsp`, `krait test`, `krait doc`,
  `krait bind` (declare the functions of a C header, such as `sqlite3.h`),
  `krait check --watch`, `krait new`.
- **C interop**: `extern fn`, `extern struct`, `CStr`, `Ptr`, callbacks,
  `[link]` in `krait.toml` with libraries, frameworks and source files of C, C++ and Objective-C, `--link`,
  `--target`/`--static`; sqlite3 bound and run.
  `extern type` is a handle that Krait frees.
- **Packages of other languages**: `use python::numpy as np;`, `use npm::lodash;` and
  `use rust::regex::Regex;` work like modules, in the same process, with callbacks and arrays that are not
  copied. `krait install pypi|npm|rust PACKAGE` adds them to a project, and functions can be written in these languages in
  a `.kr` file ([docs/INTEROP.md](docs/INTEROP.md)). Packages of Krait come from a registry
  ([docs/PACKAGES.md](docs/PACKAGES.md)), and bring what they need of the others.
- **Packages of its own**: `json`, `csv`, `args`, `dates` and `sqlite`, which are as fast as the crates
  for the same or faster ([registry](registry/README.md)).
- **Files and pipes of any size**: a `Reader` goes through a file or stdin line by line or in chunks. A tool
  that reads a log needs 2 MB of memory for 1 MB of it and for 100 MB ([docs/STDLIB.md](docs/STDLIB.md#stdio)).
- **Tasks and the network**: `async`, `.await`, channels, and web servers and clients with HTTPS
  and WebSockets ([docs/WEB.md](docs/WEB.md)).
- **Targets**: macOS and Linux, on ARM and x86-64. The tests run on macOS on ARM and on
  Linux on x86-64. On Windows there is only the interpreter.
- **Real programs**: a JSON API over HTTP with SQLite, a gzip decompressor and statistics
  over 50 million lines, each in Krait alone, measured against C, Rust, Node.js and Bun
  ([docs/REAL_TASKS.md](docs/REAL_TASKS.md)).

## Documentation

### Project laws, agent edits and parallel compute

Use [project laws](docs/LAWS.md) to check named claims and
[agent edits](docs/AGENT_EDITS.md) to check a proposed body before writing it.
[Offline locks](docs/LOCK.md) record the source and host inputs.
The opt-in [compute compiler](docs/COMPUTE.md) builds independent integer
maps, paired maps, sums and scans for CPU and Apple Metal.
See [host adapters](docs/COMPUTE_HOSTS.md) for C, C++, Rust, Python and Node.js.

### Reference

| Document | What it covers |
|---|---|
| [docs/INSTALL.md](docs/INSTALL.md) | Installing Krait on Linux, macOS and Windows (installers, release assets, building from source) |
| [docs/GUIDE.md](docs/GUIDE.md) | A tutorial: from hello world to closures, modules, std and calling C |
| [docs/STDLIB.md](docs/STDLIB.md) | Every standard library function and builtin |
| [docs/CLI.md](docs/CLI.md) | Every command, flag, environment variable and exit code |
| [docs/FFI.md](docs/FFI.md) | How to use existing C libraries, callbacks, `krait bind` |
| [docs/INTEROP.md](docs/INTEROP.md) | Packages of Python, npm and Rust in a program, and Krait libraries for C and Python |
| [docs/WEB.md](docs/WEB.md) | Web servers, WebSockets, HTTPS, HTTP clients and sockets |
| [docs/REAL_TASKS.md](docs/REAL_TASKS.md) | Three real programs, measured against C, Rust, Node.js and Bun |
| [docs/PERFORMANCE.md](docs/PERFORMANCE.md) | How Krait is fast, benchmark methodology and numbers |
| [docs/BLOOD_COMPARISON.md](docs/BLOOD_COMPARISON.md) | Measured Krait and Blood workloads, supported ports and next compiler changes |
| [docs/BLOOD_ADOPTION.md](docs/BLOOD_ADOPTION.md) | Integrated Blood-inspired features, current validation, costs and remaining work |
| [docs/EXTERNAL_VALIDATION.md](docs/EXTERNAL_VALIDATION.md) | Release baseline for native performance, interop and application checks |
| [docs/SPEC.md](docs/SPEC.md) | The language reference (grammar, types, semantics, error model) |
| [docs/SEMANTICS.md](docs/SEMANTICS.md) | Evaluation, traps, analyses and soundness notes |
| [docs/DEVELOPING.md](docs/DEVELOPING.md) | Compiler architecture, how to add features, tests, invariants |
| [docs/AGENT.md](docs/AGENT.md) | The language on one page, for agents and people who know Rust. `krait guide` prints it, and `krait guide TOPIC` the pages in [docs/guide](docs/guide) |
| [skills/krait](skills/krait/SKILL.md) | A skill for coding agents: where the guide is, errors by code, and what the prover can do. Copy the folder to `.claude/skills/` of a project, or to `~/.claude/skills/` |
| [docs/TRUST.md](docs/TRUST.md) | What is trusted and the known holes |
| [docs/THESIS.md](docs/THESIS.md) | Positioning against Rattle, with measured numbers |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Milestones M1-M9, what is done and what is blocked |
| [benchmarks/results.json](benchmarks/results.json) | Machine-readable benchmark results |

## Layout

| Path | Contents |
|---|---|
| `src/` | The compiler: lexer, parser, AST, module loader, monomorphization, checker, range analysis, interpreter, C backend, formatter, LSP, doc generator, C header binder |
| `std/` | The standard library, written in Krait |
| `docs/` | The documentation listed above |
| `tests/` | `run.sh` plus pass/fail/runtime-fail/native programs, fuzzers, LSP test, Linux check |
| `examples/` | Runnable sample programs |
| `benchmarks/` | Equal-algorithm Krait/Python/C programs plus `bench.py` and `results.json`; whole programs in `real/` |

## Testing and benchmarks

```sh
tests/run.sh                     # the whole suite (both backends, LSP, fmt, fuzzers, ...)
python3 benchmarks/bench.py     # benchmark table; writes benchmarks/results.json
tests/linux_check.sh            # compile and run the emitted C on Linux/aarch64 (docker)
tests/leak_check.sh             # macOS leaks --atExit over every tests/pass program
tests/sanitize_check.sh         # ASan + UBSan over every tests/pass program
python3 tests/fuzz.py --runs 100     # random differential fuzzing
python3 tests/prove_fuzz.py --runs 100   # prover soundness fuzzing
python3 tests/state_fuzz.py --runs 1000  # loops, borrows, casts: interpreter against sanitized native code
```

Latest snapshot: `tests/run.sh` passes 675 checks, the Linux container check
matches 88/88 programs, the differential fuzzer agrees, the leak and sanitizer
sweeps are clean (84/84 leak-free, 83/83 ASan+UBSan), and the native build is
at hand-written C `-O2` parity (1.0x) with the default checked build except
`fib` at 1.4-1.6x, and faster than C with `--memoize --parallel` (0.1x `fib`, 0.4x
`mandelbrot`). `krait check` takes about 2.5 ms.
