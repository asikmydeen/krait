# Repository Guidelines

For AI assistants and people who change the Saanru compiler. To write Saanru programs, read
`docs/AGENT.md`, which `saanru guide` prints. To set up a Saanru application or library for
coding agents, use [the project setup guide](docs/AGENT_SETUP.md).

## Project Overview

Saanru is a systems language in the style of Rust. Its functions state contracts (`requires`,
`ensures`, `invariant`, `decreases`): the compiler proves what it can, leaves a run-time check
for the rest, and reports which is which. This repository holds the compiler (`src/`, one Rust
binary), the standard library in Saanru (`std/`), the C, Metal and CUDA runtimes (`runtime/`)
and the tests.

Two promises come before any feature: nothing false is ever reported as proved, and native code
behaves exactly like the interpreter.

## Architecture & Data Flow

`analyze_overlay` in `src/main.rs` is the front end of every command that needs a checked program:

```
.snru files
  | loader.rs      lex and parse each file, follow `mod`, qualify names -> one flat Program
  | ui.rs          `ui { }` -> calls of `std::ui::Frame`; ui/css.rs and ui/style.rs turn its CSS into tables
  | sugar.rs       rewrite spellings; decreases.rs turns `decreases` into asserts
  | mono.rs        impl methods -> functions `Type::method`; one copy per type argument
  | check.rs       types, moves, borrows; check/foreign.rs turns what is done with an object of
  |                Python or JavaScript into calls of operations. Then for each function
  |                  range.rs, evidence.rs   search for proofs (not trusted)
  |                  proof.rs, logic.rs      accept or refuse them (trusted)
  | effects.rs     functions with `ui { }` only compute
  v
Program + Checked
  |- interp.rs     `run --interp`: the reference semantics; interp/tasks.rs: what may have to wait
  |- codegen_c.rs  C11 for `build`, `run` and `test`, then the C compiler
  |                  fork.rs: --parallel recursion, gpu.rs: --gpu, export.rs: --lib, cache.rs: `run`,
  |                  parts.rs: the C of a large program in several files for `run` and `test`,
  |                  link.rs: `[link]` of packages, whose sources objects.rs compiles
  |                  foreign.rs: objects of Python and JavaScript, and conversions
  |- glue.rs       what rustc gets for `extern rust`: the code of the program, and what C calls
  `- audit.rs      reads the generated C for `audit`, `--no-traps` and `--allow-effects`
```

- `mono.rs` and `check.rs` take turns until no type argument is left to infer; `check/open.rs`
  finds those that a later use decides. A round looks only at functions that are new or that the last
  one found something for: `mono::Expanded` keeps the others at their addresses, and `check::Drafts`
  what is known about them. The checker may then ask for rewrites (`apply_rewrites`) and checks the
  whole new tree, with proofs.
- Functions are checked each for itself, on all cores (`cores.rs`): `typed` and `judged` in `check.rs`
  see the rest of the program in `Whole`, which does not change meanwhile, and give all they find
  back. So nothing there may write to a table of the program or to a `thread_local!`.
- The tree has no node IDs. `Checked` holds side tables, most of them keyed by the address of an
  expression (`e as *const Expr as usize`), such as `proved_bounds` and `proved_arith`.
- `saanru run` is **native** code, cached. Without a C compiler it interprets, and says so on stderr.
- `saanru compute` (`src/compute/`) is a small compiler of its own for `u32` maps. It does not use
  `codegen_c.rs`. `laws.rs`, `agent.rs` and `lock.rs` are commands of their own as well.
- `src/registry/` is `saanru install` and its relatives. The front end only calls `registry::graph::of`,
  which reads `saanru.toml`, `packages.lock` and `.saanru/packages` and never the network.
- `fmt` and `doc` parse a single file. `lsp` runs the whole front end.
- `saanru install rust` writes modules of Saanru for crates (`src/packages/crates.rs`, from the JSON of
  rustdoc) into `.saanru/rust`, and has rustc look at every function in them.
- `saanru run --target ios-simulator` and `ios` are `src/phone.rs`, which starts the app that `src/bundle/ios.rs` makes. Its window is `runtime/window/ios.m` with
  `typing`, `device`, `voice` and `steps`, and what it shares with the Mac is `apple.m` and `metal.m`.
- Tasks, sockets, TLS, Python and JavaScript are C in `runtime/`, which a program gets when it uses
  them. Python and TLS are opened when the program runs. With JavaScript the program is an addon that
  `node` loads, and what the user starts is `runtime/launch.c`.

### Invariants

1. **Both backends change together.** Output, exit status, evaluation order, the turns of tasks and the
   text of run-time errors are the same in `interp.rs` and in native code. `tests/run.sh` compares them,
   with and without `--json`. `interp/tasks.rs` decides who goes on as `runtime/task.c` does, function by
   function.
2. **Nothing rebuilds the tree after the last `check::check`.** A cloned or moved `Expr` has
   another address: its facts are lost or land on the wrong node.
3. **`proof.rs` and `logic.rs` are the trusted kernel.** A proof they accept removes a bounds or
   overflow check from native code, so a mistake there corrupts memory. A mistake in the search
   only costs a check. Search stays outside; the kernel asks for it through the trait `Evidence`.
   It must forget what it does not understand: whatever can write to a variable has to show in
   `written` and `aliased_in`. It takes `Call(name)` for the function of that name, so the checker makes a
   `CallValue` of a call of a variable. It uses an invariant only if it has proved it, whatever a solver
   says. The interpreter keeps every check, and an error that starts with `wrong proof:` is a
   soundness bug.
4. **Nothing checks a loop invariant at run time.** One that is not proved is a compile error.
   Other contracts fall back to a check.
5. **`audit.rs` parses the generated C.** It relies on the names `saanru_f_*` and `saanru_clo_*`, on
   `saanru_fail("kind", "function", message, place)` and on helper calls that end in
   `"function", place`. A new libc function goes into `effect_of`, or programs that use it get
   the effect `extern`. What a program declares with `extern fn` is `saanru_c_*` in C
   (`extern_name`), and any mention of that name is the effect `extern`.
6. **C does not order operands.** An expression with several parts goes through `order_parts`.
   Never hoist a temporary out of the right side of `&&` or `||`. Nor does it order the arguments
   of a call: in `f(g(&x), x)`, GCC on x86-64 reads `x` first, and the compilers on a Mac do not.
   It also shows when two parts only fail: the first error counts.
7. **Every owning variable in C holds one reference.** `owned_expr` gives a value away,
   `borrowed_expr` reads it, and every way out of a scope emits its drops (`emit_scope_end`,
   `emit_all_drops`, `emit_loop_exit_drops`). Only what `main` has at its end stays, if it is
   nothing but memory (`last_drop`). Storage moves only if it is `SAANRU_RC_ALONE`: an array of
   JavaScript can show that of a `Vec` without being an owner. That of a text has its room above
   the count (`saanru_string_block`), so only `saanru_string_drop` lets go of it. In a program with
   `attempt` an error can leave at every check, call and wait, without these drops. So a variable
   that owns something is declared with `owner` and gives its value away with `handed`, and `hold`
   names what waits for another part of an expression. `runtime/` holds nothing there, or has it in
   a `SAANRU_OWNER`.
8. **Any call can let another task run.** Tasks of a thread switch in `saanru_task_*` and
   `saanru_watch_wait`, and in what calls them. C code keeps nothing across such a call in a
   variable that is static or of the thread. Work on another thread comes back with
   `saanru_task_call`, the only function of `task.c` for other threads, and values through a port
   (`runtime/port.c`). Only a task that `lends`
   may point to the one that started it: what JavaScript calls returns while its task waits. In the
   interpreter `Waits` has to find all code that can wait, and that is also what gives up the last handle of
   a task that `lends`.
9. **An object of another language is touched only where that is allowed**: one of Python with its
   lock (`saanru_py_run`), one of JavaScript on the stack that Node.js called (the start of `js.c`).
   An error must not jump over their frames: it goes through as an exception.
10. **In doubt, take the safe answer.** A builtin that is not listed has effects, a doubtful loop
   runs serially, an unproved check stays.

### What changes together

| Change | Places |
|---|---|
| Builtin function | `check.rs` (`BUILTINS` with its signature, for several types also `BUILTINS_OF_ANY_TYPE`, and `call`), `sugar.rs` (`reads`), `interp.rs` (`call_or_builtin`, `coerce_str_args`), `codegen_c.rs` (`type_of`, `call`, `prelude`, `is_pure_builtin` or `is_effectful_builtin`), `audit.rs` (`effect_of`); SPEC, STDLIB, AGENT |
| Kind of expression or statement | Rust finds only the exhaustive matches. These end in `_ =>` and need a look: `always_returns`, `may_leave`, `breaks` (`check.rs`), `collect_writes_expr` (`range.rs`), `written`, `aliased_in` (`proof.rs`), `stmt` (`share.rs`), `acts`, `expr_mentions`, `uses_root_outside_len` (`codegen_c.rs`), `expr` (`Walk` in `interp/tasks.rs`, which needs all that has parts). `Expr::children` gives nothing for `Closure` and `Value` |
| Layout of a value in a text | `Layout` in `text.rs` and `saanru_layout` in `codegen_c.rs`, which read the same; `no_layout` in `parser.rs` says what is wrong with one; `tests/format_model.py`; SPEC §11 |
| Kind of pattern | `Pattern` in `ast.rs` with its methods, `parser.rs`, `check/patterns.rs` (`shape`, and `left` for what is missing), `interp/patterns.rs`, `matches.rs`, `gfits` in `gpu.rs`, `shape` and `fits` in `proof.rs`, `narrow` in `range.rs`, `bindings` in `share.rs`, `names` in `logic.rs`; `tests/pattern_model.py`; SPEC |
| Function of the C library | Its header and types in `libc.rs`, where a `long` and a size have letters of their own for WebAssembly; `tests/libc_check.py` compares them with the headers, on macOS and on Linux |
| Syntax | `parser.rs`, and `sugar` in `fmt.rs` to print it back. Prefer a word that is special only in its place (`where`, `loop`, `decreases`) to a new keyword; SPEC, AGENT |
| Property of CSS | `set`, `computed` and the numbers in `mod p` of `src/ui/style.rs`, with the same numbers in `std/ui/style.snru`; `PROPERTIES` in `runtime/web_ui.js` if it can be computed, and `pairs` in `src/ui/page.rs` if browsers have it in another way; what `class_compare.py` reads; UI_DESIGN "Which CSS" |
| What a program tells the system, or hears of it, outside of the windows | `Ties` in `std/ui/app.snru`, and where `window.snru`, `web.snru` and `test.snru` fill it; `runtime/window/told.c`, `system.m`, `session.c` and `device.m`, or `saanru_app_is_told` for what a page does not have; STDLIB |
| What a window knows of its user and of what covers it (dark, `rem`, a keyboard, a mouse) | `Room` in `std/ui/style.snru` and its setter in `mod.snru`; `window.snru` with `runtime/window.m`, `window/desktop.c` and `window/ios.m`, a step for it in `kw_play_look`; `looksOf` and `percent` in `runtime/web_ui.js`; `test.snru`, where each window that is compared has to get it too; `tools/preview`; STDLIB "Every size" |
| Element or property of `ui { }` | `ELEMENTS` in `ui.rs`, `set_NAME` in `std/ui/mod.snru` with a `NEW_...` for pages, `tell` in `std/ui/web.snru` and `node` in `runtime/web_ui.js`, `shown` in `std/ui/test.snru`; SPEC "Elements of a window", STDLIB |
| Command or flag | `COMMANDS` in `flags.rs` and `USAGE` in `main.rs`, which `tests/cli_test.py` compares; `docs/CLI.md` |
| Error message | The code is derived from its text by `diagnostic_code` in `main.rs`, so new wording can change the code. `tests/fail/codes.txt`, `skills/saanru/references/errors.md`; for a new code also SPEC section 22 and CLI |
| Advice on names and syntax of other languages | `ELSEWHERE` and `syntax` in `suggest.rs`, with an example in `tests/names_test.py` |
| What can be done with an object of Python or JavaScript, or a conversion | `check/foreign.rs`, `foreign.rs`, `runtime/python.c`, and `runtime/js.c` with `js_help.js`; syntax also in `raw.rs`, `loader.rs` and `fmt.rs`; SPEC "Python and JavaScript", INTEROP |
| What can cross to Rust | `fits_rust` in `check/foreign.rs`, `src/glue.rs`, and `Take` and `Give` in `runtime/glue.rs`; what crates get of it in `packages/crates.rs`; SPEC "Rust", INTEROP |
| What waits | `runtime/task.c` and `interp/tasks.rs`, for ports `runtime/port.c` and `interp/port.rs`, or a `saanru_watch_wait` in `runtime/net.c`, which the interpreter refuses; STDLIB |
| How input is read | `runtime/input.c` and `interp/input.rs`, which do the same; `std/io.snru`; STDLIB, and the first example of AGENT and of its topic `io` |
| What C can do with a port | `runtime/saanru_port.h`, `runtime/port.c`; the table in INTEROP |
| Effect | `EFFECTS` and `effect_of` in `audit.rs`, by the start of the name in C (`saanru_net_`, `saanru_tls_`, `saanru_py_`, `saanru_js_`, `saanru_rust_`); CLI |
| How requests and WebSockets travel | `std/link.snru` over sockets, and for a page `std/link_page.snru` with `runtime/web_net.c` and `web_net.js`: the same types and functions in both, since `std/http.snru` uses either. A C function that no page has goes into `instead` in `effects.rs`; WEB "In a page of a browser", and `tests/web/net.py` |
| Kind of run-time error | The table with `E_RUNTIME_` in `codegen_c.rs`, `audit.rs`; SPEC section 22, `errors.md` |
| Module of `std` | `std/NAME.snru`, `std/mod.snru`, the table `STD` in `loader.rs`, and `ON_DEMAND` there if no other module uses it, or every command gets slower; STDLIB |
| Function or method of `std` | STDLIB, and its topic in `docs/guide/` if agents will look for it |
| Fields or methods of `std::vec::Vec` | Their names are fixed in `check.rs`, `interp.rs`, `export.rs`, `gpu.rs`, `compute/core.rs` and `compute/locals.rs` |
| `Lin` or `View` in `proof.rs` | Review the equations in `formal/check.py`, then update its hashes |
| Key of `saanru.toml` | `manifest.rs`, and `registry/edit.rs` if a command writes it; PACKAGES. Those of `[link]` are in `link.rs`, and in `lock.rs`; FFI. Those of `[app]` are in `bundle.rs`; CLI, where those of `[app.ios]` are on their own |
| Header that Saanru offers to C sources | A file in `runtime/include/` and a line in `HEADERS` of `objects.rs`; FFI |
| New version of a package | A folder in `registry-saanru/`, which everybody gets as soon as it is on `main`, also with the last release: so it has to compile with that one. Its line in `registry-saanru/README.md` and in `website/src/content/packages.json` |
| What a package may hold, or its hash | `registry/files.rs`. Locks in use have the old hash, so a change needs a new `FORMAT` in `registry/lock.rs` |
| Version | `Cargo.toml`, `Cargo.lock`, `docs/CLI.md`, `docs/INSTALL.md`, `docs/PACKAGES.md`, the link in `README.md` and the label at the top of the page in `website/src/shell.snru`. A release is a tag `v` + that version. Before it, `gh workflow run release.yml` tries the binaries for all systems |

## Key Directories

| Path | What to know |
|---|---|
| `src/` | One flat crate. The `//!` comment at the top of a file says what it decides and what is trusted. Read it first |
| `std/`, `runtime/` | Compiled into the binary with `include_str!`. `runtime/gpu/{prelude,machine,lane}.h` compile both as Metal and as C. A program whose values stay on one thread has its small blocks from `runtime/blocks.c` instead of `malloc`, which tools for memory errors cannot see: with a sanitizer, or `-DSAANRU_CHECK_MEMORY`, all are from `malloc`, and `main` drops everything |
| `tests/` | See [Testing & QA](#testing--qa) |
| `formal/` | Z3 checks of the kernel's linear rules, with hashes of the parts of `proof.rs` they describe |
| `tools/` | `check_evidence.py` and `check_compute.py` check evidence without the compiler |
| `examples/` | Also test input: `csv/`, `laws/`, `refinements/`, `compute/`, `rustlib/`, `sample.txt` |
| `benchmarks/` | Run by hand. The `*.json` and `*.jsonl` files are measurements, not for editing. `bench.py` overwrites `results.json` |

## Development Commands

```sh
cargo build --release --locked               # about 15 s
K=target/release/saanru
$K run --interp f.snru                         # the reference
$K run f.snru                                  # native, cached
$K check f.snru --json                         # one JSON object per error, with its code
$K contracts f.snru                            # what is proved, and by which rule
$K proofs f.snru                               # the facts behind each proof
$K build f.snru -o /tmp/f --emit-c /tmp/f.c    # keep the generated C
SAANRU_DEBUG=1 $K check f.snru                  # files and names the loader found
```

Exit status: 0 fine, 1 did not compile, 2 run-time error. There is no lint step.

### Traps

- **Never run `cargo fmt`.** `src/` is formatted by hand. rustfmt would change about 1,500 places,
  and a reformatted `proof.rs` fails `formal/check.py` in CI. Match the lines around yours.
- **Rebuild before you test.** Test scripts use `target/release/saanru` as they find it. An edit in
  `std/`, `runtime/`, `docs/AGENT.md` or `docs/guide/` needs a rebuild too. In the repository root
  `mod std;` finds `./std` first, which hides that the binary is old.
- **Flags for a program go after `--`**, as in `saanru run f.snru -- --verbose`. Any other flag that a
  command does not know is an error, and so is a second file.
- **`CC` names one program.** With flags in it `build` fails and `run` interprets. Use `--cc-flags`.
- **A generic function that nobody calls is not checked.** Its test has to call it.
- `check` wants a `main`. For a file without one, use `check f.snru --lib`.
- **A simulator that is new** tells no program when it turns dark for the first time, also none of UIKit, and if one runs then, it never does. So turn it dark and light before, as `phone()` in
  `tests/mobile/simulator.py` does. XCUITest needs a while until it sees what is new on the screen, so a test waits for a text and not for a time. The Mac of CI has three cores and needs six minutes to turn
  a new one on, which then keeps it busy for minutes. So CI runs all parts on one, with `--all`, and waits until that rests.
- **`@available` is not enough** for what only the newest SDK of iOS has: with an older Xcode the call does not compile. Put it in `#if __IPHONE_OS_VERSION_MAX_ALLOWED` as well.
  CI bundles with Xcode 26 and runs the simulator of 27.

## Code Conventions & Common Patterns

**Rust**

- No dependencies and no `unsafe`. JSON, TOML, SHA-256 and LSP are written by hand.
- State: one struct per phase with `&mut self` methods (`Parser`, `Rewriter`, `Mono`, `FnCtx`,
  `Analyzer`, `Kernel`, `Interp`, `CGen`). Globals are rare: the tables of files and places in
  `ast.rs`. Async code is only in `interp/tasks.rs`, where a task of the program is a future.
- Injection happens in one place: `Evidence` has the implementations `Finder` (search), `Recorder`
  and `Replay` (evidence files).
- Errors: a phase collects `{ span, msg }` values and returns them all. Code generation returns
  `Result<_, String>`, the interpreter `RuntimeError`. User input must never cause a panic.
- `print!`, `println!` and `eprintln!` are those of `output.rs`, which do not panic after
  `saanru guide | head -1`. What writes to stdout in another way takes `output::Stdout`.
- Messages: lower case, no full stop, names in backticks, the fix after `; ` (it becomes `hint` in
  JSON): ``format!("`{}` cannot be used as a value; call it", name)``.
- Text of a program is bytes in the interpreter (`Text`), and so is the message of a run-time error. It need
  not be UTF-8, so make no `String` of it but for JSON.
- Comments: `//!` for a file, `///` for what holds and why. Nothing that repeats the code.

**Generated C**

- Write into the buffers of `CGen` (`protos`, `closures`, `workers`, `bodies`). A helper for a type
  is emitted once:

  ```rust
  let name = format!("saanru_drop_{}", mangle(&t.to_string()));
  if !self.emitted_drop.insert(name.clone()) {
      return Ok(Some(name));
  }
  ```

- An edit must not change the C of other functions, or `saanru run` compiles more than it has to: `tmp_counter` and the
  others begin anew in each function. So a name at file scope that has such a number also has the function in it. A macro
  cannot declare a `static` variable: `parts.rs` would not know that its function has to be in one place.
- Names: `saanru_f_` functions, `saanru_s_` types, `saanru_clo_` closures, `v_` variables, `saanru_cpu_` CPU
  pool, `saanru_gpu_` GPU. `mangle` writes any other character as `_<hex>_`: `saanru_f_add_5f_bounded`.
- A new `#include` in the prelude can clash with an `extern fn` of a program, as `<time.h>` does
  with `clock_gettime`.

**Saanru (`std/`, tests)**

- It is not Rust. `Maybe { Yes, No }` instead of `Option`, no `pub`, never `*x`, `str_from("text")`
  for a `String`. `println` takes values, not a template.
- In `std`, constructors are free functions (`std::vec::new(capacity, sample)`), paths are written
  in full (`std::vec::Vec<String>`), and misuse traps; `try_get` and `try_pop` return a `Maybe`.
  What a generic method only reads is a `Lent<K>`: a `str` when `K` is `String`.

**Docs and commits**

- Short plain sentences, headings in sentence case, and what is *not* covered. Numbers come with
  machine, command and number of runs.
- Code, tests and docs go into one commit. The subject says what changes for the user, imperative,
  no prefix, no full stop: `Return copies that outlive what they were made from`. The body says
  why, and names the test.

## Important Files

| File | Role |
|---|---|
| `src/main.rs` | Entry point: commands, front end, error codes, policies |
| `tests/run.sh`, `tests/compute/suite.sh` | The two test suites. Neither runs the other |
| `.github/workflows/` | `check.yml` and `compute.yml` run on every pull request, `release.yml` on a tag |
| `docs/DEVELOPING.md` | More on each module, recipes, and what each test script checks |
| `docs/SPEC.md`, `docs/SEMANTICS.md` | The language. SPEC section 23 lists what is missing |
| `docs/TRUST.md`, `docs/FORMAL.md` | What "proved" rests on. Read both before you touch the kernel |
| `docs/PACKAGES.md` | Packages and registries, for users |
| `docs/CLI.md`, `docs/STDLIB.md` | Flags, builtins, `std`. `USAGE` and `std/*.snru` win over them |
| `docs/AGENT.md`, `docs/guide/*.md` | The language on one page, and more for each topic, compiled into the binary. Agents pay for every byte of the first: it may have 9,000 with `SKILL.md`, a topic 2,500. A new topic goes into `src/guide.rs` |

Records, not references, so do not rewrite them to match the code: `docs/AGENT_FIRST_*.md`,
`docs/AGENT_TRIAL.md`, `docs/BEND_BASELINE.md`, `docs/BEND_ADOPTION_PLAN.md`, `docs/COMPARISON.md`.

## Runtime/Tooling Preferences

- **Rust**: stable, edition 2021, built with Cargo. No version is pinned.
- **C**: `cc`, clang or gcc. Generated code is C11.
- **Python 3** for test scripts, standard library only; `formal/` needs `z3-solver==5.5.0.0`. Run
  them from the repository root.
- **z3 or cvc5** is optional. With one on the `PATH` more contracts are `proved: smt`, so reports
  differ between machines.
- **Platforms**: CI tests macOS and Linux. Windows is only built, and `run` and `test` always
  interpret there, so keep Unix-only code behind `#[cfg(unix)]`. `tests/run.sh` has to work in
  bash 3.2, `install.sh` in POSIX `sh`.

| Variable | Effect |
|---|---|
| `SAANRU_CACHE` | where `run` and `test` keep binaries, and `install` repositories |
| `SAANRU_REGISTRY`, `SAANRU_OFFLINE=1` | another registry; nothing from the network |
| `SAANRU_PATH` | more directories with modules, separated by `:` |
| `SAANRU_SMT` | the solver to use |
| `SAANRU_UI_PLAY`, `SAANRU_UI_KEYS=linux`, `SAANRU_UI_TIMES=1` | in programs with a window: events to play, as in `tests/ui/window/events.txt`, and these with the keys of Linux; how long frames took |
| `SAANRU_UI_DESKTOP=1` | on a phone a play has a window and a mouse as on a Mac, and not the whole screen |
| `SAANRU_PREVIEW_PLAY` | events for the small window of `saanru preview`, as `tests/preview_test.py` has them: then no window comes to the front |
| `SAANRU_UI_SYSTEM`, `SAANRU_UI_FONT`, `SAANRU_VULKAN_DEVICE` | in the same on Linux: `wayland` or `x11`; the font; a part of the name of the device |
| `SAANRU_THREADS` | in built programs and in the compiler: number of threads |
| `SAANRU_GPU` | in built programs: `off`, `host` or `metal` |
| `SAANRU_PYTHON`, `SAANRU_NODE` | the `python3` and `node` to build with; `SAANRU_NODE` also in built programs |
| `SAANRU_LIBPYTHON` | in built programs: the library of Python to open |
| `SAANRU_OPENSSL` | in built programs: the folder with `libssl` and `libcrypto` for `std::tls` |
| `SAANRU_WILD_GUESSES` | a seed: offers the kernel wrong facts, to test it |
| `SAANRU_TEST_CLOCK=1` | in the interpreter time passes only while every task waits, as with `tests/test_clock.h` in native code |
| `SAANRU_PARTS` | `off`: `run` and `test` compile the C of a program in one piece; `all`: in parts also if it is small, and it is an error when that fails |
| `SAANRU_REQUIRE_ALL=1` | `tests/run.sh` fails for what it cannot test, as in CI |

## Testing & QA

`$K` is `target/release/saanru`. No test script builds it.

```sh
tests/run.sh NAME..              # only the cases with one of these in their name: 1 s for one program
tests/run.sh -j 12               # everything: language, both backends, tools, short random runs
sh tests/compute/suite.sh $K     # 25 s: laws, agent edits, locks, refinements, compute
cargo test --release --locked    # 27 unit tests: intervals, linear prover, kernel, packages
```

- CI runs all three on Linux and macOS, and also `tests/sanitize_check.sh` (Linux),
  `tests/leak_check.sh` (macOS), `formal/`, `tests/fault_test.py` and 16 random tests with new
  seeds. Windows gets a `cargo check --target x86_64-pc-windows-msvc`, which works on every system.
- The whole of `tests/run.sh` took 25 min with `-j 12` on a Mac with 18 cores that had other work too (one
  run). One case after the other, version 0.4.0 took 67 min on the Mac of CI and 103 on its Linux, so
  CI gives each system four machines, one part for each, and the sanitizers one of their own.
- A time limit in a test is only there to end what hangs. The Macs of CI can be ten times slower than yours, so give a command 600 s, and what you wait for 60 s.
- `tests/run.sh` prints `FAIL (...)` lines, then what this machine cannot test, then `N/M tests
  passed`. Work with single cases, `tests/run.sh pass/hello.snru`, and run it all once at the end. With
  `-j` the lines come in the order in which the cases end. `--part I/N` runs one of N parts, as CI
  does, `--list` prints the names, and `--times FILE` writes how long each case took. Start it as
  `tests/run.sh`: `bash tests/run.sh` in the built-in shell of an agent tool can report a false
  `library: CSV filter from C`.
- With `-j` each process has its own `SAANRU_CACHE` and folder, and what cannot run beside others has a
  lane: files with fixed names, clocks, servers, windows. The top of `tests/run.sh` says how a case is
  written and which lane it needs. On a Mac it takes the lock `/tmp/saanru-window.lock` for each window
  itself, so never start it inside of that lock.
- Cases with Python need a `python3` with a shared library, and those with JavaScript Node.js 20.12.
- There is no coverage tool. A fix comes with a case that failed before. A change to the provers
  comes with a longer run of the random tests. After a change to `proof.rs`, also break it on
  purpose and see that a test notices.

### Cases

| Directory | A case | What has to hold |
|---|---|---|
| `tests/pass` | `x.snru`, `x.out` | stdout and stderr are `x.out`: interpreted, native, `--parallel`, `--memoize --parallel`, and after `fmt` |
| `tests/fail` | `x.snru` and **a line in `codes.txt`** | rejected with these codes |
| `tests/runtime_fail` | `x.snru` | status 2 and the same error in both backends |
| `tests/native` | `x.snru`, `x.out`, `// link: LIB` | native output is `x.out`; the interpreter refuses with status 2. A name with `python` or `javascript` in it is skipped without that language |
| `tests/native_fail` | `x.snru`, `x.out` | native code stops with status 2 and prints `x.out` |
| `tests/proofs_open.snru` | an `assert` | is never proved |
| `tests/proofs_must_trap.snru` | a function `test_*` | stops with an error |

New files in the first five are found by glob. The messages of `tests/fail` programs with other
languages in them are in `MESSAGES` of `tests/names_test.py`. Checks of reports, policies, `library/`, `gpu/` and
`recursion/` are written out in `tests/run.sh`, each behind an `on` with its name.

```sh
n=my_case
$K run --interp tests/pass/$n.snru > tests/pass/$n.out 2>&1    # record, then read it
$K build tests/pass/$n.snru -o /tmp/$n && /tmp/$n 2>&1 | diff - tests/pass/$n.out
$K check --json tests/fail/$n.snru                             # its codes; codes.txt is sorted by name
$K run --interp tests/runtime_fail/$n.snru; echo $?            # 2
cargo test --release linear_prover_is_sound                  # one unit test
```

### Which checks for which change

| Changed | Run first (`python3 -B` for `.py`) |
|---|---|
| `parser.rs`, `fmt.rs` | the case; `$K fmt` on it, and again on the result |
| `check.rs` | cases in `fail` and `pass`; `tests/state_fuzz.py`, `tests/literal_fuzz.py` |
| `text.rs`, `check/texts.rs`, and `saanru_laid` and `saanru_join` in `codegen_c.rs` | `cargo test --release text`; `tests/format_model.py 60 S`; `tests/pass/text_values.snru`, `tests/pass/text_add.snru` |
| `check/patterns.rs`, `matches.rs`, `interp/patterns.rs` | `tests/pattern_model.py 100 S`; `tests/pass/match_*.snru`, `tests/pass/let_patterns.snru`; `tests/gpu/fuzz.py` |
| `range.rs`, `evidence.rs` | `cargo test --release`; `tests/prove_fuzz.py`, `tests/assign_fuzz.py`, `tests/assert_fuzz.py $K` |
| `proof.rs`, `logic.rs` | the same, and `tests/proof_fuzz.py`, `tests/data_fuzz.py`, `formal/check.py`, `formal/test_guards.py` |
| `interp.rs`, `codegen_c.rs` | `tests/fuzz.py`, `tests/order_fuzz.py $K`, `tests/state_fuzz.py`, `tests/literal_fuzz.py`, `tests/tree_model.py`, `tests/pattern_model.py`, `tests/u64_model.py`, `tests/f32_model.py`, `tests/float_model.py`; `tests/sanitize_check.sh` (1 min) |
| ownership, `std/`, `runtime/blocks.c` | `tests/vec_model.py`, `tests/map_model.py`, `tests/text_model.py`; `tests/fault_test.py $K` (3 min, with `--few` 15 s); `tests/leak_check.sh` (macOS, 2.5 min) |
| `std/hash.snru` | `tests/hash_test.py $K` |
| `src/mono.rs`, `src/mono/copies.rs` | `tests/pass/impl_for_one_type.snru`, `tests/fail/vec_no_equal.snru`; `tests/state_fuzz.py`; `saanru check --timings` of `examples/ui/tasks` before and after |
| `runtime/floats.c`, `runtime/positions.c` | `tests/float_model.py --runs 100000`; `tests/pass/text_positions.snru` |
| `runtime/files.c`, and `read_part` in `interp.rs`, which does the same | `tests/pass/file_parts.snru` |
| `runtime/disk.c`, `interp/disk.rs`, which take the same steps, `std/{fs,dirs,settings,settings_disk}.snru` | `tests/pass/file_moves.snru`; `tests/files_test.py $K`, also with `--runs 1000` and a new seed |
| `runtime/follow.c`, `watch` in `std/fs.snru` | `tests/follow_test.py $K --runs 20` on macOS and Linux, there also with `--cc-flags "-fsanitize=address,undefined"` and `=thread` |
| `std/settings_page.snru`, `runtime/web_store.{c,js}`, the files in `runtime/web.js` | with `WASI_SDK_PATH` and Node.js 24: `tests/web/files.py $K` |
| `runtime/input.c`, `interp/input.rs`, `std/io.snru` | `tests/pass/io_reader.snru`; `tests/stream_test.py $K --runs 1000 --large 100` |
| `share.rs`, `fork.rs`, `runtime/cpu/`, `--parallel` | `tests/race_fuzz.py`, `tests/recursion/fuzz.py $K` |
| `gpu.rs`, `runtime/gpu/` | `tests/gpu/fuzz.py $K`; `sh tests/gpu/float.sh $K` |
| `src/compute/`, `runtime/`, laws, locks, agent edits | `sh tests/compute/suite.sh $K`, with `--metal` on a Mac |
| `audit.rs`, helpers in generated C | `tests/audit_check.py` |
| `libc.rs`, `extern fn` | `tests/libc_check.py`, with `CC=gcc` and `CC=clang` on Linux |
| `benchmarks/real/` | `tests/real_test.py`; then `benchmarks/real/bench.py`, and the numbers in `docs/REAL_TASKS.md` |
| `bundle.rs`, `std/ui/app.snru`, `runtime/app.c` | `tests/bundle_test.py $K` on macOS and Linux, and with `--window` |
| `bundle/ios.rs`, `phone.rs` | the same on a Mac with Xcode, where stand-ins sign and are the phone; `tests/mobile/simulator.py $K --bundle` |
| `runtime/window/{ios,typing,device,voice}.m`, what is for `PHONE` in `std/ui/window.snru` | `tests/mobile/simulator.py $K --touch` (3 min): XCUITest taps, types, scrolls and turns a phone that it makes for itself. What once went wrong is in `tests/mobile/touch/hard.snru` |
| `runtime/window/{apple,steps}.m` and `metal.m` on a phone | `tests/mobile/simulator.py $K --plays` (4 min, or with a name such as `edit`): what programs print and show there is the same as on a Mac |
| `runtime/tls_phone.{c,m}` | `tests/net_test.py --short --simulator DEVICE tls client websocket` with a simulator that is on: the clients run there, and the servers here |
| What only a real phone can say | `tests/mobile/device.py $K` with one that is connected (10 min): files, `https`, frames, pictures of its looks and the plays, with a report. `--device` also takes a simulator, to try the script |
| `std/ui/app.snru`, `tray`, `runtime/window/{told,session}.c`, `system.m` | `tests/pass/ui_app.snru`, `tests/fail/ui_tray.snru`; `tests/ui/window/told/` on macOS and Linux; `tests/ui/window/told.py $K` on both, which is the desktop on Linux; `tests/web/ui.py $K --only told`. A play shows no notification and no icon: look at those by hand, and at the question of macOS before the first notification |
| `flags.rs`, `cache.rs`, `cc.rs`, commands in `main.rs` | `tests/cli_test.py $K` |
| `parts.rs`, `Sites` in `ast.rs`, names in `codegen_c.rs` | `cargo test --release parts`; `tests/parts_test.py $K`; what a program does at all also with `--all` (4 min), on Linux with `CC=gcc` and `CC=clang` |
| `link.rs`, `objects.rs`, `inputs.rs` | the same, on macOS and on Linux with `CC=gcc` and `CC=clang`; `tests/link_fuzz.py $K --runs 500`; `tests/registry_test.py $K`; `tests/locks/check.py $K` |
| `runtime/net.c`, `runtime/tls.c`, `std/{net,tls,http,wire}.snru` | `tests/net_test.py`, also with `--cc-flags "-fsanitize=address,undefined"` |
| `runtime/port.c`, `saanru_port.h`, `interp/port.rs`, `port.rs`, `check/port.rs` | `tests/pass/task_port*.snru`, `ui_port.snru`; `tests/native/port_*.snru`, `tests/native_fail/port_*.snru`; `port_many.snru` with `-fsanitize=thread`; `tests/ui/window/port.snru`; `benchmarks/ports.snru` before and after; and the next row |
| `runtime/task.c`, `interp/tasks.rs`, `std/task.snru` | `tests/pass/task_*.snru`, `tests/runtime_fail/{deadlock,task,thread}_*.snru`; `tests/task_fuzz.py --runs 1000` (1 min); `tests/fault_test.py $K`; `tests/net_test.py`; `benchmarks/tasks.snru` before and after; what is for `__wasi__` as in the next row |
| `runtime/web.js`, `src/wasi.rs`, `WEB_STACK` in `codegen_c.rs`, `WEB_UNWINDING` in `cc.rs` | with `WASI_SDK_PATH` and Node.js 24: `tests/web/tasks.py $K`; `tests/task_fuzz.py --runs 300 --web`. The C of a program with `attempt` is compiled as C++ for the web, so all that is generated and all in `runtime/` that a page can have is valid as both |
| `foreign.rs`, `check/foreign.rs`, `raw.rs`, `runtime/{foreign,python,js,launch}.c`, `js_help.js` | the cases with `python` and `javascript` in their names in `native`, `native_fail` and `fail`; `tests/fault_test.py $K` with them; `tests/names_test.py $K`; `tests/sanitize_check.sh`; `benchmarks/foreign/` before and after |
| `std/ui/layout.snru` | `tests/ui/css_compare.py --runs 10000` (3 min, needs Chrome), then with `--runs 400 --save` if places changed on purpose; `tests/ui_fuzz.py`; `benchmarks/ui/layout.snru` before and after |
| `src/ui/svg.rs`, `src/ui/icons.rs`, `std/ui/pictures.snru` | `cargo test --release svg`; `tests/pass/ui_icon.snru`, `ui_image.snru`; `tests/ui/css_compare.py --pictures`; on a Mac `tests/ui/window/pictures/`, and look at the picture |
| `runtime/window/remake.c`, `sys_encode` in `system.m` and `pango.c` | on a Mac and on Linux `tests/ui/window/remake.snru` with `remake.py`, as `tests/run.sh` does it; `tests/web/ui.py $K` for `ui_remake` in `web_ui.js` |
| `std/ui/drop.snru`, `runtime/window/{drop,carry}.c`, `system.m` | `tests/pass/ui_drop.snru`; `tests/ui/window/drop/` on macOS and Linux with `drop.py`, as `tests/run.sh` does it; on Linux `tests/ui/window/dragged.py $K`, which drags them with a real pointer; `tests/web/ui.py $K` |
| `std/ui/menu.snru` | `tests/pass/ui_menu.snru`, `ui_menu_icon.snru`, `tests/fail/ui_menu.snru`; on a Mac `tests/ui/window/menu.snru`, and open the menus by hand: a test shows none |
| `std/ui/reader.snru` | `tests/pass/ui_spoken.snru`; on a Mac `tests/ui/window/reader.snru` |
| `std/ui/{matrix,motion,space,moving}.snru` | `tests/pass/ui_looks.snru`, `tests/pass/ui_moving.snru`; on a Mac `tests/ui/window/looks.snru` and `graphics.snru`, and look at their pictures; `tests/ui/class_compare.py --moves` |
| `dialog`, `Options` and questions of the system | `tests/pass/ui_dialog.snru`; on a Mac `tests/ui/window/dialog.snru` |
| `window`, and what belongs to one window (`Pane`, `kw_win`) | `tests/pass/ui_windows.snru`, `tests/fail/ui_window.snru`, `tests/ui_fuzz.py`, `examples/ui/notes`; `tests/ui/window/windows.snru` on macOS and Linux, and look at its pictures; opening and closing 1,000 windows |
| `std/ui/sizes.snru`, `src/sizes.rs` | `tests/pass/ui_sizes.snru`; `tests/cli_test.py $K`; `$K sizes --touch` in each folder of `examples/ui`, on macOS and Linux, whose fonts differ |
| `std/ui/preview.snru`, `src/preview.rs`, `tools/preview`, `kw_play_look` in `runtime/window/events.c` | `tests/preview_test.py $K` on macOS and Linux, and look at a preview by hand |
| `rem`, `@media`, `@container` and `env()` in `src/ui/{css,style,page}.rs`, `std/ui/style.snru`, and how `mod.snru` uses them | `cargo test --release ui::`; `tests/pass/ui_sizes.snru`; `tests/ui/class_compare.py --runs 600`, and with `--page`; `tests/web/ui.py $K --only sizes`; `tests/ui_fuzz.py` |
| `std/ui/pointer.snru`, `Inbox` | `tests/pass/ui_pointer.snru`; `tests/ui/window/pointer.snru` in a window on macOS and Linux, with `-- test`, and in `tests/web/ui.py --only pointer`: all print the same |
| `std/ui/canvas.snru`, `runtime/window/canvas.c`, `runtime/web_canvas.js` | `tests/pass/ui_canvas.snru`, `tests/fail/ui_canvas.snru`; `tests/ui/picture_compare.py canvas canvas-text`, and `canvas-page canvas-text-page`; `tests/ui/window/canvas.snru` on macOS and Linux and in `tests/web/ui.py --only canvas` |
| `src/ui/fonts.rs`, `runtime/window/fonts.c`, `std/ui/fonts.snru` | `cargo test --release ui::`; `tests/ui/window/fonts` on macOS and Linux and in `tests/web/ui.py --only fonts`: all print the same; `tests/ui/picture_compare.py fonts`; `tests/ui/app/wrong.snru` |
| `std/ui/{gauge,tabs,tip}.snru`, `runtime/web_controls.{js,css}` | `tests/pass/ui_controls.snru`; `tests/ui/window/controls/` in a window on macOS and Linux, with `-- test`, and in `tests/web/ui.py --only controls` and `--only touch`: all print the same, and look at the pictures; `tests/ui/window/reader.snru`; `tests/ui_fuzz.py` |
| `std/ui/rows.snru`, `std/ui/stuck.snru` | `tests/pass/ui_rows.snru`, with `-- 5000`; `tests/ui/css_compare.py --sticky`; `tests/ui/window/rows.snru` and `sticky.snru` in a window on macOS and Linux and in `tests/web/ui.py` with `--only`: all print the same; the last four cases of `benchmarks/ui/bench.snru` |
| `std/ui/tiles.snru`, `src/ui/picture.rs` | `cargo test --release ui::`; `tests/pass/ui_backgrounds.snru`; `tests/ui/picture_compare.py backgrounds backgrounds-in-boxes`; `tests/ui/window/surfaces/`, and `tests/web/ui.py $K --only surfaces` |
| `std/ui/clip.snru` | `tests/pass/ui_shapes.snru`; `tests/ui/css_compare.py --shapes`; `tests/ui/picture_compare.py shapes`; `tests/ui/window/surfaces/`, and `tests/web/ui.py $K --only surfaces` |
| `std/ui/edit.snru` | `tests/pass/ui_edit.snru`, `ui_menu_icon.snru`; on a Mac `tests/ui/window/edit.snru`, and `select.snru` with `select_linux.txt` |
| `runtime/window/caret.c`, `kw_visual_step` and `kw_caret_at` | `sh tests/ui/window/input.sh /tmp/input` and `tests/ui/window/walk.snru` on macOS and Linux |
| `std/ui/select.snru` | `tests/pass/ui_select.snru`; on a Mac `tests/ui/window/select.snru`, and look at its pictures |
| `runtime/window/{draw,planes,film}.c`, `metal.m`, `vulkan.c`, `shaders/` | `tests/ui/picture_compare.py` and `film_compare.py` (need Chrome); `tests/ui/window/graphics.snru` on macOS and Linux, whose pictures are the same; `SAANRU_UI_TIMES=1` before and after. The shaders are in `metal.m` and in `shaders/`, which `make.py` compiles |
| `std/ui/web.snru`, `runtime/web_ui.{js,c}`, `runtime/web.css`, `src/web.rs`, `src/ui/page.rs` | with `WASI_SDK_PATH` and Chrome: `tests/web/ui.py $K`, and with `--measure` before and after; for CSS `tests/web/ui_classes.py $K --runs 600`. What a `window` of `window.snru` offers to `mod.snru` is in `web.snru` too |
| `runtime/window.{m,c}`, `std/ui/window.snru` | on a Mac the programs of `tests/ui/window/` as `tests/run.sh` plays them, and look at the picture; `examples/ui/tasks`; `SAANRU_UI_TIMES=1` before and after. A new function is in `window.m`, `ios.m`, `desktop.c` or `pango.c`, `window.c` and `window.snru` |
| `runtime/window/{desktop,input,wayland,x11,pango,atspi}.c` | the same programs on Linux: they run without a screen where there is none, and `SAANRU_UI_SYSTEM` with a desktop such as `sway` or `openbox`. gcc and clang give no warnings. `runtime/window/check_vulkan.py` |
| `std/ui/mod.snru`, `src/ui.rs` | `tests/pass/ui_*.snru`; `tests/ui_fuzz.py`; `benchmarks/ui/bench.snru`, whose counts are in `bench.out`, and with `time` before and after |
| `src/ui/css.rs`, `src/ui/style.rs`, `std/ui/{style,matrix,motion}.snru` | `cargo test --release style`; `tests/pass/ui_looks.snru`; `tests/ui/class_compare.py --runs 3000` (2 min, needs Chrome), and with `--page`; `tests/ui/app`; `tests/ui_fuzz.py`; `benchmarks/ui/styles` before and after |
| `src/ui.rs`, `src/effects.rs`, `std/ui/` | `tests/pass/ui_*.snru`, `tests/fail/ui_*.snru`; `tests/names_test.py $K`; `tests/ui_fuzz.py --runs 400` |
| `src/glue.rs`, `runtime/glue.rs`, `runtime/rust.c` | the cases with `rust_` in `native`, `native_fail` and `fail`; `tests/rust_packages.py`; `tests/sanitize_check.sh`; `benchmarks/foreign/rust.snru` before and after |
| `src/packages/` | `tests/pypi_packages.py`, `tests/npm_packages.py`, `tests/rust_packages.py`; for `crates.rs` also real crates: `SAANRU_DEBUG=1 saanru install rust regex` says what rustc refuses |
| `loader.rs`, `manifest.rs`, `toml.rs`, `src/registry/`, `src/packages/needs.rs` | `cargo test --release`; `tests/registry_test.py $K` (90 s, needs `git`, no network; without npm, Cargo and venv it leaves out `needs`) |
| `check/keeps.rs` | `tests/fail/text_kept.snru`, `tests/pass/text_lent_kept.snru`; `tests/state_fuzz.py` |
| `suggest.rs`, `check/names.rs`, `check/open.rs`, `BUILTINS` | `tests/names_test.py $K` |
| `lsp.rs`, `check --watch` | `tests/lsp_test.py`; `tests/watch_test.py $K` |
| README, `skills/`, `docs/guide/`, most guides in `docs/` | `tests/guide_check.py` compiles their `saanru` blocks, follows the topics `ffi` and `lib`, and checks how long the guide is. SPEC and the docs not in its list `DOCS` are not checked |

Random tests take `--runs N --seed S`. Exceptions: `$K N S` for `assert_fuzz.py`, `recursion/fuzz.py`
and `gpu/fuzz.py`, `N S` for `tree_model.py`,
`pattern_model.py`, `format_model.py`, `text_model.py` and `map_model.py`.
