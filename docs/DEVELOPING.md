# Developing Saanru

This is the reference for changing and extending the Saanru compiler: what each
file does, how the pipeline fits together, the invariants any change must keep,
and step-by-step recipes for common additions.

## Repository layout

```
saanru/
  src/                  the compiler, written in Rust (no dependencies)
    main.rs             CLI, pipeline driver, diagnostics
    output.rs           `println!` and the like, for when nobody reads the output
    flags.rs            the flags of every command, and what to say about others
    suggest.rs          names close to one that does not exist, and what to write for
                        names and syntax of other languages
    lexer.rs            tokens
    ast.rs              AST types + free_vars (closure capture analysis)
    parser.rs           recursive-descent parser (+ desugars for loops and let tuples)
    loader.rs           module loading, imports, name qualification
    ui.rs               `ui { }`, turned into calls of `std::ui::Frame` right after loading
    ui/                 css.rs reads CSS; style.rs makes rows of numbers of classes and properties
    effects.rs          that functions with a `ui { }` only compute, after the last check
    sugar.rs            rewrites shorter spellings, before anything looks at types
    decreases.rs        `decreases` clauses, turned into asserts
    mono.rs             impl desugaring, traits, generics (monomorphization)
    check.rs            type checker, ownership/move checker, borrow checker, contracts
    check/              open.rs: type arguments that a later use decides;
                        names.rs: what to say about names that do not exist;
                        keeps.rs: whether a closure in a function can keep a text it was lent;
                        port.rs: what can go through a port, and what `on_thread` gets;
                        foreign.rs: objects of Python and JavaScript, as calls of operations;
                        patterns.rs: what the arms of a `match` say;
                        texts.rs: `f"..."` and `a + b` of texts
    range.rs            interval analysis + linear prover: finds facts and contract proofs
    evidence.rs         finds proofs for the checker; reads, writes and prints evidence
    proof.rs            the proof checker: derives obligations, accepts or refuses proofs
    logic.rs            which functions its proofs may unfold
    share.rs            what a thread or parallel loop only reads
    interp.rs           tree-walking interpreter (reference semantics)
    interp/tasks.rs     tasks in it, and what may have to wait for one
    interp/port.rs      ports of `std::task`, as `runtime/port.c` has them
    interp/input.rs     files and stdin piece by piece, as `runtime/input.c` has them
    codegen_c.rs        C11 backend, runtime, optimizations (memoize, parallel)
    foreign.rs          objects of other languages in C, and conversions from and to them
    raw.rs              where code of another language in a `.snru` file ends
    glue.rs             the crate that rustc compiles for `extern rust`
    libc.rs             the functions of the C library: their headers and types
    port.rs             the values in ports, in C: what needs their type
    matches.rs          a `match` that a `switch` in C cannot do
    text.rs             layouts such as `>8.2`, for `f"..."` and `format`
    fork.rs             recursion on several threads (`--parallel`)
    gpu.rs              recursion as a state machine for the GPU (`--gpu`)
    split.rs            one closed form of recursion, for native and compute code
    export.rs           shared library, C header and Python module (`--lib`)
    cache.rs            compiled programs kept for `saanru run`
    parts.rs            the C of a large program in parts, for `run` and `test`
    cores.rs            questions about many functions, answered on all cores
    bundle.rs           `saanru bundle`, and what `[app]` in saanru.toml says
    sizes.rs            `saanru sizes`: what does not fit in windows of every size
    preview.rs          `saanru preview`: a program in a window of any size, and the one in which one chooses
    link.rs             `[link]` of saanru.toml, and the commands that link a program
    objects.rs          sources of packages and the window, compiled alone and kept
    inputs.rs           the files that something in the cache was made from
    cc.rs               finds the C compiler, or says what to install
    packages/           npm, pip and Cargo installation, which Python and Node.js to use;
                        rust.rs: building with Cargo; crates.rs: modules for crates;
                        needs.rs: what packages of Saanru need of the three
    audit.rs            reads the generated C: where it may stop, what effects it has
    laws.rs laws/       named project laws (`saanru laws`)
    agent.rs            queries and edits of typed functions (`saanru agent`)
    lock.rs             record of the inputs of a build (`saanru lock`)
    compute/            maps over u32 for CPU and GPU (`saanru compute`)
    fmt.rs              formatter (`saanru fmt`)
    guide.rs            the pages of `saanru guide`, from docs/
    docgen.rs           Markdown docs from doc comments (`saanru doc`)
    lsp.rs              language server (`saanru lsp`)
    bind.rs             parser for C declarations (`saanru bind`)
    toml.rs             the part of TOML that saanru.toml and packages.lock use
    manifest.rs         what is in saanru.toml
    registry/           packages: `saanru install`, `remove`, `update`, `search`, `publish`
  std/                  the standard library, in Saanru itself (mod.snru imports the rest)
    vec.snru str.snru map.snru set.snru result.snru path.snru fs.snru io.snru json.snru task.snru py.snru node.snru
    dirs.snru, and settings.snru with settings_disk.snru (settings_page.snru for pages)
    net.snru tls.snru http.snru with link.snru (link_page.snru for pages), and wire.snru, which reads HTTP and is proved
  runtime/              C, Metal and CUDA sources that go into the programs built
    blocks.c            memory for small values, where all values stay on one thread
    floats.c            floats as text and text as floats
    positions.c         `str_positions`: which of many bytes are in a set
    files.c             `file_read` in pieces, from files that stay open, and `remove_file`
    disk.c              files and folders as wholes: `replace`, `copy`, `rename`; src/interp/disk.rs does the same
    input.c             `std::io::Reader`, `read_line` and `stdin_read_all`: one buffer for each input
    task.c              tasks: stacks, who is next, timers and descriptors
    cpu/loop.c          loops that several threads run (`--parallel`), with the sums and errors of one thread
    port.c              queues between threads, and what C calls of them: `include/saanru_port.h`
    net.c tls.c         sockets, files to send, signals; TLS with the OpenSSL of the system
    web.js              what a page and Node.js give a program for the web: its start, clock, files and the stacks of tasks
    web_net.c web_net.js   requests and WebSockets of a page, in place of the sockets in `net.c`
    web_store.c web_store.js   what `std::settings` keeps in a page
    foreign.c           what Python and JavaScript have in common
    python.c            CPython, opened when it is first used
    glue.rs rust.c      what Rust and Saanru hand each other, on both sides
    js.c js_help.js     JavaScript, for a program that `node` loads as an addon
    launch.c            what the user starts of such a program
  tests/
    run.sh              the main suite: the language, both backends and the tools
    compute/            suite.sh, the second suite: `saanru compute`, laws, agent edits,
                        locks and refinements, with the cases in agent_edits/ laws/ locks/
                        compute_evidence/ compute_hosts/ cpu_pool/ metal_runtime/ refinements/
    pass/               *.snru + *.out: must run and print the recorded output
    fail/               *.snru: must be rejected by the compiler, with the codes in codes.txt
    runtime_fail/       *.snru: must compile but fail at run time (exit 2)
    native/             *.snru + *.out: native-only programs (C libraries, pointers, Python,
                        JavaScript, Rust, the order of tasks)
    native_fail/        *.snru + *.out: native-only programs that stop with an error (exit 2)
    real_test.py        the programs of benchmarks/real, against references in Python
    libc_check.py       src/libc.rs against the headers of the system
    try.sh              a binary as a user has it, without the repository; for releases
    main/               a `main` that returns a `Result`
    modules/            multi-file module test
    packages/           two-package path-dependency workspace
    *_packages.py       offline PyPI wheel, npm module and Cargo crate integration tests
    crates/             the crates for that, a small tokio among them, and shop.snru, which uses them
    policies/           programs for what `check`, `contracts` and `audit` report
    library/            shared libraries, called from C and from Python
    recursion/ gpu/     recursion with `--parallel` and with `--gpu`, each with a fuzzer
    doc/                documented sample for `saanru doc`
    bind/               a C header for `saanru bind`, its library, and a program that calls it
    ui/                 layout against a browser: css_compare.py, font.py, places.snru, and trees.txt with
                        trees.out for tests/run.sh
    fmt/                layout.snru, which `saanru fmt` has to leave as it is, and members.snru
    runner/             pass/fail test files for `saanru test`
    docker/             Dockerfile with a Linux gcc toolchain
    proofs_open.snru      claims that must never be called proved
    proofs_must_trap.snru programs that must stop with an error
    fuzz.py *_fuzz.py *_model.py   random programs, see "What each harness checks"
    test_clock.h        time that passes only while every task waits, for task_fuzz.py
    web/tasks.py        programs with tasks as a page runs them, in Node.js, against native code
    web/files.py        settings and files of a page, in Node.js with a storage that is a file
    web/ui.py           programs with `ui { }` as pages in Chrome, against `std::ui::test`
    web/net.py          requests, WebSockets and caches of a page in Node.js and Chrome, against native code
    web/ui_classes.py   random classes of Tailwind in such a page, against Tailwind's own CSS
    guide_check.py      compiles the code blocks in the runnable docs, and measures the guide
    guide/              the C library that the topic `ffi` calls
    lsp_test.py         scripted LSP session
    watch_test.py       `check --watch` against `check`
    registry_test.py    packages: versions, the lock, git, publishing, what is refused
    cli_test.py         flags, arguments of the program, and notes about the interpreter
    parts_test.py       programs whose C is compiled in parts, and what an edit compiles again
    bundle_test.py      what users install: its files, libraries, signature, and how it starts; also for a phone
    mobile/             programs on an iPhone of Xcode's simulator, used by XCUITest, and with the plays of ui/window; device.py for a real one
    link_fuzz.py        random changes of the files that a program with `[link]` is made of
    names_test.py       what wrong names and uses that disagree are answered with
    net_test.py net/    sockets, TLS, web server and clients against those of Python
    stream_test.py      files, stdin and pipes piece by piece, and the memory for a large log
    files_test.py       folders and settings of a program, and what a crash leaves of them
    follow_test.py      what a program is told of the changes in a folder
    audit_check.py      every run-time error the tests hit must be listed by `saanru audit`
    linux_check.sh      compiles and runs the generated C on Linux (docker)
    leak_check.sh       runs every pass program under macOS leaks --atExit
    sanitize_check.sh   builds and runs every pass program under ASan + UBSan
  formal/               Z3 checks of the proof checker's rules for linear facts
  tools/                checkers of evidence that do not use the compiler, and helpers
  benchmarks/           tasks.snru and foreign/: what tasks and calls of other languages cost;
                        packages/: those of the registry against libraries of other languages;
                        equal-algorithm .snru/.py/.c programs + bench.py + results.json,
                        and recorded measurements of audits, kernels and agents
  examples/             runnable sample programs, which the tests use too
  skills/saanru/         a skill for agents that write Saanru; it leads to `saanru guide`
  docs/                 references and guides (the README lists most), this file, and
                        records of audits, trials and plans
  install.sh            installer for Linux and macOS (release download, SHA-256
                         check, cargo fallback, PATH setup in the shell profile)
  install.ps1           installer for Windows (PowerShell 5.1+/7+)
  .github/workflows/    check.yml and compute.yml test every pull request; release.yml
                        builds every target and publishes the release archives +
                        SHA256SUMS when a v* tag is pushed
```

## Build and run

```sh
cargo build --release                      # builds ./target/release/saanru
./target/release/saanru run file.snru
tests/run.sh -j 12                         # main test suite (needs cc), 12 cases at once
sh tests/compute/suite.sh target/release/saanru   # second suite (needs cc, c++, rustc, node)
python3 benchmarks/bench.py               # benchmark table
tests/linux_check.sh                      # Linux container check (needs docker)
python3 tests/fuzz.py --runs 200          # long differential fuzz
python3 tests/prove_fuzz.py --runs 200    # prover soundness fuzz
```

The compiler has no dependencies, so `cargo build` is the only setup step.
The suites expect `./target/release/saanru` to exist already and do not build it.
`std/`, `runtime/`, `docs/AGENT.md` and `docs/guide/` are compiled in: build again after a
change there.

### Build the website locally

Install [WASI SDK 35](https://github.com/WebAssembly/wasi-sdk/releases/tag/wasi-sdk-35)
and run from the repository root.

```sh
rustup target add wasm32-wasip1
export WASI_SDK_PATH=/path/to/wasi-sdk
site=$(mktemp -d)
tools/build-site.sh "$site"
node --no-warnings tests/web/playground.mjs "$site/try/assets/compiler.json" "$site/try/worker.js"
python3 -m http.server --bind 127.0.0.1 --directory "$site" 8000
```

The Saanru programs in `website/src/` and `website/try/page.snru` generate the
HTML. Open `http://127.0.0.1:8000/try/` to check and interpret source with the
WebAssembly build of the compiler. The worker uses the built-in prover and the
bundled standard library. The terminal compiler supports native builds and
host interop.

## The pipeline

```
source .snru files
      │  loader.rs: lex + parse each file, follow `mod`, resolve `use` and paths
      ▼
Program (one flat AST, item names qualified as "mod::name")
      │  sugar.rs: desugar       - shorter spellings, `decreases` as asserts
      │  mono.rs: desugar_impls  - impl blocks become `Type::method` functions,
      │            traits are collected, trait impls are validated
      │  mono.rs: monomorphize  - specialize generic functions, structs, enums,
      │            and impl templates for every concrete type argument
      ▼
monomorphic Program
      │  check.rs: check()      - type check, move check, borrow check, contracts;
      │            per function range.rs and evidence.rs look for proofs, and
      │            proof.rs accepts or refuses them
      ▼
Checked + Program
      ├── interp.rs  (saanru run --interp)   reference semantics
      └── codegen_c.rs (saanru build, saanru run)   C11 source -> cc -> native binary
```

`main.rs` coordinates this in `analyze_overlay`. `monomorphize` and `check` repeat while
the checker finds type arguments that were left out. When it asks for rewrites
(`apply_string_methods`, `apply_rewrites`), the new tree is checked once more: what is
known about an expression is kept by its address, so nothing may rebuild the tree after
the last check. `fmt`, `doc`, `bind` and `new` work directly on one file and skip the
pipeline; `lsp` runs it up to `Checked`.

## Module reference

### `src/lexer.rs`
`Tok` enum (keywords, punctuation, `Ident`, `Int`, `Float`, `Str`, `Doc(String)`,
`InnerDoc(String)`), `Token { tok, span }`, and
`lex(src) -> Result<Vec<Token>, Vec<LexError>>`. Comments are skipped; `///`
and `//!` become doc tokens.

### `src/ast.rs`
- `Span { line, col, file }`: 1-based, and the file as an index into `module_files()`,
  0 for the one the compiler was started on.
- `Type`: `I8..I64`, `U8..U64`, `F32`, `F64`, `Bool`, `Str`, `CStr`, `Ptr`,
  `String`, `Unit`, `Thread`, `Array(Box<Type>, usize)`, `Named(String)`,
  `Param(String)`, `App(String, Vec<Type>)`, `Ref(Box<Type>, bool)` (`&T`/`&mut T`),
  `Fn(Vec<Type>, Box<Type>)`, `Tuple(Vec<Type>)`, `Dyn(String)`, plus the
  internal `IntLit` and `Never`.
- `Expr { kind: ExprKind, span }` with `Int`, `Big` (above `i64::MAX`), `Float`, `Str`,
  `Bool`, `Var`, `Unary`, `Binary`, `Call`, `GenericCall`, `Index`, `Field`, `StructLit`,
  `ArrayLit`, `ArrayRepeat`, `TupleLit`, `Closure`, `CallValue`, `Borrow`,
  `MethodCall`, `Cast`, `Try` (`e?`), `Value` (an `if`, `match` or block used as a
  value) and `Check` (an overflow check the checker puts around narrow arithmetic).
  `children()` gives the direct parts, and none for `Closure` and `Value`, which hold
  statements.
- `Stmt`/`StmtKind`: `Let`, `Assign`, `Expr`, `Return`, `Give` (what a `Value` ends
  with), `If`, `While { cond, invariants, decreases, body }`, `Break`, `Continue`,
  `Block`, `Match { scrutinee, arms }`.
- Items: `Fn(FnDecl)`, `Const(ConstDecl)`, `Struct(StructDecl)`, `Enum(EnumDecl)`,
  `Trait(TraitDecl)`, `Impl { trait_name, ty, methods, type_params, span }`, `Mod`, `Use`.
- `free_vars(block, params) -> Vec<String>`: names a block uses but does not
  declare; used by closures (capture) in the checker, interpreter and backend.

### `src/parser.rs`
`Parser::new(tokens).parse_program()`. Notable behaviour:
- `for i in a..b` and `for x in arr` are desugared right in the parser into a
  block plus a `while` loop (the counter advances before the body so `continue`
  terminates).
- `let (a, b) = e;` is desugared into a hidden binding plus one `let` per
  element (flattened into the enclosing scope).
- A `let` with another pattern becomes a `match` with one arm in a hidden binding, plus one `let`
  per name (`LET` in `ast.rs`). The checker looks at the pattern and leaves only the value
  (`Rewrite::Matched`), so what comes after it sees fields. If there is a variant in the pattern, the
  `match` stays and gives the names.
- `f"a{x:>5}"` comes from the lexer as `Text`, the tokens of the value, `TextNext` and `TextEnd`, so tools that
  go through tokens see the names in it. It becomes a call of the builtin `JOIN` with a `SHOW` for each value.
  Their names have a `.`, so that no function of a program can hide them. `a + b` of texts becomes `ADD`, and
  `s = s + x` a `str_push`, once the checker knows the types (`Rewrite::Joined`, `Rewrite::Appended`).
- `|x: i64| -> i64 { ... }` closures; `||` is the empty parameter list.
- The parser is speculative where syntax is ambiguous (`f<T>(...)` calls vs
  `Name<T> { ... }` literals, `a < b` comparisons).
- `///` doc comments are attached to the next item/method; `//!` to the module.

### `src/loader.rs`
- `load(root, source, graph, overlay)`. `source` is the text of the first file if an editor
  has it; `graph` is what `registry::graph::of` found.
- Module search for `mod name;` (`Tops::find`): next to the file (`name.snru` or
  `name/mod.snru`), then the working directory, then the dependencies of the package the file
  is in, then `SAANRU_PATH` entries. A package skips the working directory. `std` is looked
  up once, for the first file; the last place is the binary (`STD`).
- A file is one `Unit`, however many `mod` lead to it (`by_file`). The program, each package
  and `std` are trees: `Modules::outwards` looks for a path in a module and those around it,
  up to the top of the tree. Prefixes only have to be unique (`Tops::prefix`): the program
  picks the name of a package that it loads itself, any other has its own.
- Flattens modules to qualified names. `use a::b::c;` imports the last segment.
  `Enum::Variant` resolves through the parent item. A `Rewriter` qualifies
  every name in expressions, types and patterns (tracking local scopes so
  variables are left alone). A plain name that is left as it is means an item of the
  program, so in a package that is an error.
- Hooks: `SAANRU_DEBUG=1` prints the unit/module table to stderr.

### `src/ui.rs`

`lower` runs after the loader and before `prune`, so that what the new code calls in `std` stays. A
function that returns a `Ui<M>` gets a `&mut Frame<M>` and a slot as its first parameters and
returns nothing; the types of functions change in the same way. `ExprKind::Ui` is gone after that.

- A new element or property goes into `ELEMENTS`. Each property needs a `set_NAME` in
  `std/ui/mod.snru`, and `shown` in `std/ui/test.snru` has to print it, or no comparison sees it.
- What the checker says about the new code goes through `ui::plain`, which puts the words of the
  program back. `tests/names_test.py` has the messages of `tests/fail/ui_*.snru`.
- Type arguments that are inferred go by function and place. So new code writes its own
  (`Maybe::No<T>()`), because it has the place of what it was made from.
- `tests/pass/ui_blocks.snru` changes a window 400 times at random. `std::ui::test` compares it with
  a new one each time.
- Closures that `ui.rs` makes, and handlers, have `lends`: what they capture does not count as moved.
- Icons: `Icons` in `ui.rs` finds the file or one of `ui/icons.rs`, `ui/svg.rs` makes numbers of it, and `lower` puts them into `std::ui::pictures`. Those of
  `ui/icons.rs` were drawn for Saanru. A new one is the `d` of a path on 24 x 24, and a unit test sees that it stays inside.
- Images: `std/ui/pictures.snru` reads their size for tests. A window asks `runtime/window.m`, which tells it with an event when it knows. Who has the `Frame` gives it the size
  (`set_natural`), since the frame itself must read no files.
- Pictures from others (`Picture::resized`, `to_jpeg`, `to_png`): `runtime/window/remake.c` makes them larger and smaller, the same on every system, between `sys_decode` and
  `sys_encode` of the system. `web_ui.js` has a canvas for it, and the program stops there until that is done.
- Classes: `Looks` in `ui.rs` reads the CSS of a package when a class of it comes up. `style::look`
  gives a row for each combination of states and widths, and `lower` puts the table into
  `std::ui::style::table_text`. An error of the checker about a computed property is named by its
  place (`names`), since `set_pixels` is for many of them.
- The window: `std/ui/window.snru` has the loop and draws, `runtime/window.m` is the system on macOS and `runtime/window/desktop.c` on Linux. `runtime/window/shared.h` says which part does what. A program that mentions `saanru_win_`
  gets `window.c`, starts through `kw_main`, and is linked with the object of `src/packages/window.rs`, which `src/objects.rs` keeps in the cache.
- The window on a phone: `runtime/window/ios.m` is `window.m` for UIKit, and [UI_DESIGN](UI_DESIGN.md#the-window-on-a-phone) says how it works. `kw_kind()` is 2 there, which is `PHONE` in `window.snru`: then the program does not paint the caret, answers what a finger
  means (`meet_finger`), and says with each change what the text with the focus is (`tell_typing`). `src/packages/window.rs` compiles it for the target, as it does `tls_phone.m`. `src/phone.rs` finds the simulator or the phone, starts the
  program, and hands on what it prints: `kw_ends` writes its status into a file, since `simctl` does not say it.
- Several windows: what is about one of them is in a `Pane` of the `Frame`, a `Pane` of `window.snru`, and a `kw_win` of `shared.h` with a `KWOwn` or `sys_window` of the system. In all four one is chosen, and what follows is
  about that. Code that goes through all elements has to ask `is_here`, or it lays them out for a window that is not theirs.
- What every element can hear of (`HEARD` in `ui.rs`) goes through `std/ui/pointer.snru`. A window, a page and a test put what happened into the `Frame` (`hovered`, `focused`, `top`, the pointer), and
  ask `next`, `next_scrolled`, `next_frame` and `is_lost` who has to be told until nobody is left. A new event is a bit there, next to `POINTER` in `mod.snru` and `OF_POINTER` in `web_ui.js`.
- Files that are dropped: `takers` of the `Frame` are the elements with an `on_drop`, and `std/ui/drop.snru` finds the one around the pointer. `runtime/window/drop.c` has the two events and what the program
  answers, `system.m` the side of macOS, and `carry.c` that of Wayland and X11. The system asks at once whether a file may be dropped, on another thread than the program, so it gets the last answer. In a page
  `web_ui.js` decides that itself, by a bit of the state of each element.
- A `canvas`: `ui.rs` turns the colors in calls on a `Canvas` into numbers (`PAINTS` says which arguments they are). A new call is a number in `canvas.snru` with its place in `COUNTS`, `name_of` and `written`, the same in `runtime/window/canvas.c` and in
  `runtime/web_canvas.js`, and a line in the scenes of `tests/ui/picture_compare.py`.
- Fonts: `css.rs` reads `@font-face`, `style.rs` finds the names of a `font-family`, `fonts.rs` gives them numbers, and `files.rs` has the bytes. `runtime/window/fonts.c` reads the table that `fonts.rs` writes.
- `slider`, `progress`, `tabs` and `tip`: what they do is in `std/ui/{gauge,tabs,tip}.snru`, for a window, a page and a test, and how they look in a page in `runtime/web_controls.css` with the same numbers. `lower` puts `false` into
  `is_used` of each file whose element the program does not have, so that `prune` leaves the rest out. Their parts in CSS (`PARTS` in `ui/css.rs`) are looks of their own in the table, behind that of the element. The numbers of an
  element are a `Gauge` of the `Frame`, which is gone with it: who has told `update` something asks `gauge::is_there` before it goes on.
- What the system and the program say to each other outside of the windows is in `std/ui/app.snru`. The `Inbox` has it as `ties`: who wants to hear something, and functions that tell the system something. A window, a
  page and a test each put their own there, so a test sees it all. `runtime/window/told.c` has what is the same on both systems, `system.m` the side of macOS, and `session.c` all of it on Linux, which is D-Bus: notifications,
  `StatusNotifierItem` with `com.canonical.dbusmenu`, and `org.freedesktop.Application` for a second start. A `tray` is a node like a `menu` (`std/ui/menu.snru`), and a choice in it is the event of a menu.
- Rows of a `list` with several heights, and headers: `rows.snru` finds them and says where they are, and `stuck.snru` moves what stays at an edge after everything has its place. `lower` puts `false` into
  the `is_used` of both when no element needs them, so other programs do not have that code. `tiles.snru` and `clip.snru` have one too.
  `leave_out` in `ui.rs` knows each function that says `false` then by its name in `switches`. Write the call itself in the condition: a `let` hides it.
- What CSS asks of the window and its user is in the `Room` of `std/ui/style.snru`: how large it is, `rem`, and what covers it. `marks` of a class in `src/ui/style.rs` are the lengths at which it looks otherwise, each about a width, a height or a
  container (`Axis`). `fit_containers` in `mod.snru` lays out once more where a container has another width than it was dressed for. Each size of a window can make styles of its own: `thin_out` throws away those that nobody has any more.
- `std/ui/sizes.snru` finds what does not fit, for a test (`misfits`), for `saanru sizes` and for the window of a preview. It goes by the boxes alone. `lower` puts into its `table` where the program has each element, only if somebody asks. `saanru sizes` runs the program with `SAANRU_UI_SIZES`, which
  says what to look at and where the answer goes. `saanru preview` runs it with `SAANRU_UI_PREVIEW`: then `std/ui/preview.snru` is in it, draws what covers the window, and its stdin is a connection with `src/preview.rs`, which sends steps as those of `SAANRU_UI_PLAY`. The small window is `tools/preview`, a program of its
  own that reads what to show from stdin and prints what was chosen. `SAANRU_PREVIEW_PLAY` plays events in it, and then no window comes to the front.
- In a play `text 200` says how large letters are, `covered 0 59 0 34` what covers the window on the left, above, on the right and below, `keyboard 300` how high a keyboard is, and `touch 1` that there is no mouse.
- `src/effects.rs` goes through the calls of such functions after the last check, with
  `Checked::methods`. A builtin that is not listed in its `builtin` counts as an effect unless
  `is_pure_builtin` knows it.

### `src/sugar.rs` and `src/decreases.rs`
`desugar(&mut Program) -> Vec<(Span, String)>` reports names of types that do not exist,
turns `decreases` clauses into plain asserts (`decreases::apply`), and rewrites shorter
spellings, such as `&x` for an argument that a builtin only reads (`reads`).

### `src/mono.rs`
- `desugar_impls(&mut Program) -> Result<TraitRegistry, Vec<MonoError>>`:
  turns `impl Type { fn m }` into functions named `Type::m`, collects trait
  signatures (name, arity, return type, parameter types, self kind), validates
  `impl Trait for Type`, fills in default trait method bodies, and keeps
  generic inherent impls as `ImplTemplate`s. Functions without `self` in those
  become generic functions, such as `std::vec::Vec::new`.
- Type arguments: `infer` in `check.rs` records what it finds in
  `TraitRegistry::found`, by function and position, and the next round expands the
  program with it. What an expression leaves open is a `Type::Open` until a use decides
  it (`src/check/open.rs`); a round that found something is not looked at further.
  `literals` holds what only integer literals decided. It is used when a round finds
  nothing else, since any other use may ask for another number type.
- A function's name as a value: `fn_value` in `check.rs` records its type the same
  way and `apply_fn_value` writes a closure that calls it. `variant_value` does so for `Error::Io`.
- `e?` (`ExprKind::Try`) needs types too: `check.rs` `try_expr` records the enclosing
  return type in `TraitRegistry::found`, and `apply_try` then writes the `match`.
- `monomorphize(&Program, &mut TraitRegistry) -> Result<Program, Vec<MonoError>>`:
  a fixpoint over worklists:
  1. specialize structs and enums (`vec<T>` -> `vec<i64>` named `std::vec::Vec<i64>`),
  2. instantiate `impl<T> ...` templates for every specialization (registering
     `(type, trait)` pairs for generic trait impls). Those of the library only where something calls them:
     `src/mono/copies.rs` finds the calls that are easy to see, and `uncopied` in `src/check/open.rs` asks
     the next round for the rest. That leaves out 30 % of the functions of a program with a window.
     A copy that fails since its type has no `==` goes again if nobody calls it, and is an error of the call
     otherwise (`idle`, `at_calls`). A method of `impl Vec<i64>` comes first,
  3. instantiate generic functions (`id<i64>(5)` -> `id<i64>`) with bound
     checking (`T: Show` requires an impl).
  Specializations are named `base<arg1, arg2>`.
- `is_builtin_generic(name)`: `Buffer` is handled by the compiler, never
  monomorphized.

### `src/check.rs`
The final check takes the program, the trait registry and the last round of
type inference. Declaration tables survive expression rewrites. Per-expression
types survive only when the last round typed every function against the same
declarations and no later rewrite changed the tree. Proofs always run on the
final tree.

1. Collects structs, enums, enum variants (payload types), function signatures.
   Validates struct fields, extern structs, extern `fn` signatures (only FFI
   types).
2. Per function builds `FnCtx` with a scope stack of `VarInfo { ty, moved, mutable }`,
   active borrows and literal values, and walks the body:
   - expression typing, including `IntLit` unification, casts, indexing
     (arrays and `Vec` through `indexable_elem`), field access (auto-deref of
     reference fields), methods, closures, tuples, `dyn Trait` coercion and
     dispatch, extern functions and enum constructors;
   - ownership: reading a non-`Copy` variable as a value moves it; reads through
     a place do not; comparisons borrow; structs/enums/arrays/strings are
     non-`Copy`, references and closures are `Copy`; branches that always
     return do not contribute to the merged move state;
   - borrows: one borrow per `let r = &mut x` (Lexical + NLL: expires after the
     last use of `r` in the block); struct-literal and closure borrows are
     lexical; conflicts are errors;
   - contracts: `requires` sees parameters, `ensures` also sees `result`;
     both must be `bool`.
3. Per function calls `range::analyze`, gives what it found to `proof::check`, and
   records what that accepted: `proved_bounds`, `proved_arith` and the
   `ContractReport`s (status `Proved`/`Runtime`, rule `constant`/`interval`/
   `linear`/`smt`/`runtime`). An invariant that is not proved is an error, since
   nothing checks it at run time, and so is a precondition that is provably false.

`Checked` carries everything the backends need: `structs`, `enums`, `fns`,
`type_traits`, `traits`, `main_ret`, `reports`, and tables that are keyed by the
address of an expression, such as `proved_bounds` and `proved_arith`.

### `src/range.rs`
- `analyze(f, fns, consts, locals) -> FnFacts` with `ensures`, `ensures_rules`,
  `invariant_errors`, `call_obligations`, `asserts`, and `guesses`: what may hold where
  paths meet, for the proof checker to confirm.
- `Interval { lo, hi }` over `i64` with `Bound::{NegInf, Int(i64), PosInf}`,
  `Truth::{True, False, Unknown}`, `State { vars, notzero, le_facts, lt_facts,
  linear_facts, types, ... }`.
- `Analyzer` evaluates expressions to intervals, refines states from branch
  conditions (`refine_comparison`), and walks statements (`exec_stmt`).
Loops
  widen written variables, re-apply the ascending-induction lower bound,
  assume invariants and the loop condition; after a loop written variables are
widened again, then invariants and the negated condition are assumed.
- `linear_proves` / `linear_proves_cmp` / `linear_infeasible`: the small
Fourier-Motzkin linear prover over the rationals described in
`docs/SEMANTICS.md`.
- `smt_proves`: an external solver, asked last, for contracts, invariants and
  preconditions only.

### `src/evidence.rs`, `src/proof.rs` and `src/logic.rs`
- `proof::check` walks a function and derives, from the program alone, what has to hold
  (obligations: contracts, invariants, asserts, array indexes, integer arithmetic) and
  what is known there (facts). It adds up the proofs it is offered and never searches.
- It asks for them through the trait `Evidence`: `Finder` searches, `Recorder` also
  writes the answers down, `Replay` reads them from a file (`saanru proofs --verify`).
- `logic::functions` says which functions a proof may replace by their definition.
- `proof.rs` and `logic.rs` are trusted, see [TRUST.md](TRUST.md). `formal/check.py`
  holds hashes of `Lin` and `View`: after a change there, review its equations before
  you update them ([FORMAL.md](FORMAL.md)).

### `src/interp.rs`
- `Value`: `Int`, `Big` (a `u64` above `i64::MAX`), `Float`, `Bool`, `Str` (`str`),
`OwnedStr` (`String`), `CStr`, `Ptr`, `Array`, `Buffer`, `Struct`, `Enum`,
`Ref(Rc<RefCell<Value>>)`, `Closure(Rc<ClosureData>)`, `Tuple`, `Thread`, `Task`, `Line`, `Input`, `Unit`.
- `Text`, which `Str` and `OwnedStr` have, is bytes, and so is the message of a `RuntimeError`: what comes from
  outside need not be UTF-8, and has to stay as it is. `telling` puts such a text into a message, `os_text` gives
  it to the system. Only JSON makes it UTF-8 (`from_utf8_lossy`, and `saanru_json` in C, which has to do the same).
  `splits` (`saanru_splits` in C) says whether a place is inside a character, where a slice stops. A byte from 128
  to 191 may also be in none: `continues` only says that it looks like it. `str_raw_slice` cuts anywhere, for `split`
  and `replace`.
- `Env` is a flat slot vector with `Cow` keys (names borrowed from the AST when
possible) plus `pending` write-backs for `&mut` locals.
- `Interp::run_main()` runs `main` and returns its value (the CLI turns an
  integer into the exit code); `run_named(name)` runs a test function.
- `call_decl()` is `enter()`, which binds parameters (with `coerce`) and checks `requires`,
the body, and `leave()`, which checks `ensures` when `check_contracts` is on and gives the value.
- `eval()` / `exec_block()` / `exec_stmt()` walk the tree. What is left of an expression once
its parts are evaluated is a function of its own (`binary`, `element`, `part`, `builtin`),
because `tasks.rs` needs it as well.
- `freeze()` evaluates the indexes in a place ahead of the place, once and from left to right. For a read it
  only does that where the order shows (`order_shows`), because it is slower.
- `assign()` writes variables, struct fields, tuple fields, array elements, and
`Ref` cells; `lvalue()` / `path_steps()` / `apply_steps()` handle nested places;
`flush_pending_for()` makes `&mut` write-backs visible as soon as the referent is
next accessed (needed for NLL).
- `call_or_builtin()` implements the builtins; `coerce_str_args()` views `String`
arguments as `str` at the `str` parameter positions.
- `Own` is what each task has for itself, such as the functions it is in.

### `src/interp/tasks.rs`
- A task is a future, and `take_turns()` polls them one after the other, on one thread.
  `Turns` decides who goes on. It has the functions of `runtime/task.c`, and has to do the
  same: a change in one of them needs one in the other.
- `Walk` evaluates what may have to wait, and calls `Interp` for everything else. An expression
  that has parts needs an arm in `Walk::expr`: what waits below `Interp::eval` ends the program
  with "extern function `saanru_task_...` is not available".
- `Waits` finds what may wait before the program runs: calls of functions and closures that
  do, and all code that may give up the last `Handle` of a task. If that uses variables of
  others, whoever had it waits for the end of the task (`settle`). In a program without
  tasks nothing waits, and only `Interp` runs.
- A value in a variable stays there until its block ends, also after the variable has handed it over. Nobody
  notices, except for a task and for an open file (`holds`). `Takes` finds the variables that hand over one of
  those, the same ones as `takes_of` of the C backend, and they give it up.
- With `SAANRU_TEST_CLOCK=1` time passes only while every task waits. `tests/test_clock.h` does
  that for native code, so timers end in the same order every time.

### Ports: `runtime/port.c`, `src/interp/port.rs`, `src/port.rs`, `src/check/port.rs`
- A `Port` has a `PortEnd`, an `extern type`. Natively each thread has one end of its own, and all handles there are
  that one, so a loop knows whether somebody else can still send. `spawn` makes the end for a thread where it gives other
  values their own storage (`own_fn`, `saanru_port_move`). C counts apart, with `saanru_port_keep`.
- A task that waits stands in a queue of its end, which only its thread touches. Another thread puts the value in, puts the end
  on the list `rung` of that loop and rings its bell. The loop then has as many tasks go on as there are values. It is one
  list for each loop, so 1,000,000 values that come while the program is awake ring it only once.
- `saanru_ports_hear` keeps `saanru_poll` from saying that there is a deadlock.
- The builtins `port_new`, `port_send` and `port_take` are for `std/task.snru` alone. They know the type of a value, `port.c` only its size.
- The interpreter has one thread, so its port is a list. What a thread sends always has room, because nobody could make some
  before that thread ends.
- An error about what cannot go through a port belongs to who calls `Port::new`, and not to the library: `called_from`.
- `CALLBACKS` in `codegen_c.rs`: a closure that C has runs only on the thread that gave it to C.

### `src/interp/input.rs` and `runtime/input.c`
- An `Input` is what a `std::io::Reader` holds: where more comes from, a buffer, and what is left in it.
  `read_line` and `stdin_read_all` are made of the same functions, because all who read stdin share one
  `Input`. Both files have to do the same.
- A call takes what the buffer has, and asks for more until it has all of a line or a chunk. So a long line
  grows in the text that the program gets, and the buffer does not.
- One reads at a time (`busy`, `turns`, and a lock for the stdin of several threads). When a run-time error
  stops it, what it had goes back into the buffer (`saanru_input_left`, `give_back`).
- Only what is no file on a disk can keep a program waiting (`slow`). Natively a task then waits for the
  descriptor, as in `net.c`. In the interpreter it asks the file, which says at once when nothing is there
  (`Input::there`), and asks again a little later (`Walk::look`). So only the readers have the file, and it is
  closed with the last of them, whatever a task waits for.
- Nobody may change how stdin behaves, because other programs have it too. The same goes for `/dev/fd/3` on a
  Mac, and Windows has no way to ask. There another thread reads (`Doors` in `tasks.rs`), which nothing can stop
  before something comes: a pipe stays open until then, and what comes first is lost to other programs. In this
  program it is not: a piece belongs to its `Place`, and not to the input that asked for it. So who reads there next gets
  what a cancelled read has brought, and nobody else reads at a place while a thread does. That
  thread gets a millisecond. What came later than it was asked for gives the other tasks a turn, or input that
  is always a little late would keep them out.
- `saanru_task_cancel_input` stops the reads of a task. What it runs in an `attempt` is a task of its own, marked as `attempt`, and
  gets that as well, also when it begins later.
- `saanru_input_gave` says how the last call went. Nothing may come between the two.

### `src/codegen_c.rs`
- `generate(program, checked, COptions) -> Result<String, String>`: emits the
  prelude, typedefs, prototypes, `main` wrapper, closure/worker bodies, then
  function bodies.
- `COptions { check_contracts, bounds_checks, source_name, memoize, parallel,
  library, run, tests, gpu }`.
- `TypeRegistry` topologically sorts C typedefs (`add`, `ctype`, `deps_of`):
  structs, enums (tag + tagged union), arrays, buffers, tuples, function
  closures, `dyn Trait` unions.
- `CGen` holds the emission buffers (`protos`, `bodies`, `closures`, `workers`),
the local scope stack (`locals`, mirrored by `finalizers` and `hoist_stack`),
and the type/helper tables.
- Key methods:
  - `function()`: one Saanru function -> one C function, plus contract checks and
  a fall-through epilogue.
Params are dropped at the exit.
- `stmt_into()` / `stmt_into_inner()`: statements.
`block_into` / `block_into_inline`:
    scopes (push/pop locals, emit finalizers + drops).
- `expr()` / `binary()` / `call()` / `lvalue()`: expressions.
Notable rewrites:
    `for`/tuple `let` are already gone (parser-desugared); `match` becomes a
    switch or an if-chain, or with guards what `src/matches.rs` writes; methods become calls to `Type::method`; `dyn` methods
    become `saanru_vcall_*`; closures become `saanru_clo_N` + `saanru_env_N`.
- Ownership/drop machinery: `owns`, `clone_fn`, `drop_fn`, `owned_expr`,
`emit_drops`, `emit_all_drops`, `emit_scope_end`.
- Temporaries: `hoist_named` / `borrowed_expr` / `borrowed_str_expr` plus the
`hoist_stack` frames; `serial_while` creates and drops condition temporaries per
iteration.
- Errors that `attempt` catches: a program without one has none of this (`catches`). With one, each
  variable that owns something ends with what `owner` gives, a `cleanup` of C, and `saanru_task_stop`
  leaves the functions with `_Unwind_ForcedUnwind`, which calls those on the way. `handed` takes the
  value out of such a variable and leaves zeros, and `parameters` puts what comes in into some. The
  difficult part is what is in no variable yet, such as the first argument of a call while
  the second one is computed: where one part of an expression may stop (`may_stop`) and another one is
  owned, `hold` gives them names. A new expression that takes owned values from several parts needs that
  too. No error leaves functions of Python, JavaScript or Rust that way: `saanru_task_visit` ends it before
  them, and it comes up again after the operation.
- Aggregates: `eq_fn` (structural equality), `render_fn` / `print_stmt`
(printing), `buffer_helpers` (per-element-type buffer functions), `spawn_helper`
(threads), `dyn_method_call` (virtual dispatch).
- Fewer copies: `takes_of` finds the variables and places whose value a statement can hand
  over, because nobody reads them before they get a new one; `appended` lets
  `s = str_push(s, x)` grow `s` where it is; `takes_all` moves out of a value without a name
  what the arms of a `match` bind; and `is_view` says that a slice, a trimmed text or a number
  as text, which somebody only looks at, needs no storage. `rests` and `may_lose` decide
  whether the text it is a part of stays until the statement ends. All of them say no when in
  doubt, and then there is a copy.
- Memory: a text or `Buffer` that grows stays where it is, if `SAANRU_RC_ALONE` says that nobody
  else has the block. That is not the same as `!SAANRU_RC_SHARED`: an array of JavaScript shows
  the storage of a `Vec` without being an owner. New places of a large `Buffer` are zeros that
  take no memory before somebody writes to them (`saanru_zero`).
- Where no thread, library or other language can get at a value, `generate` takes
  `runtime/blocks.c`, whose blocks come from pages with one size each. Tools that look for
  memory errors need every block from `malloc`: a sanitizer turns that on by itself, and
  `-DSAANRU_CHECK_MEMORY` does it for others, as in `tests/leak_check.sh`. Then `main` drops
  what it still has, too; otherwise the end of the program does (`last_drop`).
- Automatic parallelization: `plan_parallel` (analysis of `Facts`) and
`gen_parallel` (worker function, thread management in the driver, serial fallback).
- Runtime prelude (`prelude()`): C11 runtime helpers (refcounted strings and
buffers, checked arithmetic, file I/O, format, exec, time, threads, print).
- `abi_ctype` / `abi_param`: C types for the FFI boundary. No header clashes with an
  `extern fn`, since each has a name of its own in C (`extern_name`): a function that
  calls the one in the header, for what `src/libc.rs` lists, and another name for the
  same symbol otherwise.

### More of native code
- `src/matches.rs`: arms that are tried one after the other (`is_switch` says when). A guard is the first statement of the
  body of its arm (`StmtKind::Guard`), so that all that goes through statements sees it; who runs a
  `match` asks it before the arm takes anything (`MatchArm::guard`).
- `src/fork.rs` and `src/gpu.rs` add to `CGen`: versions of recursive functions whose
  calls are tasks (`--parallel`), and a state machine for the GPU ([GPU.md](GPU.md)).
- `src/share.rs`: `only_reads` decides what threads may share. Trusted as well.
- `src/export.rs`: wrappers, header and Python module for `--lib`.
- `src/foreign.rs`: the operations that `check/foreign.rs` writes, such as `py.method`, become calls of
  `runtime/python.c` and `runtime/js.c`. `into_object` and `from_object` emit a function for each type
  that is converted. JavaScript gets the operations of an expression as one script, since each
  way to Node.js costs about 80 ns.
- `src/glue.rs`: `generate` writes a crate root and a module for each `.snru` file with Rust in it, whose
  first lines are those of the file, so that messages of rustc have the right ones. For each function
  there is one with a C interface. It takes pointers to values of Saanru, and `Take` and `Give` in
  `runtime/glue.rs` convert them; that file has a type with the same layout for each kind of value. `For` says how long a
  parameter has to live, `Handle` which values are gone. `wait` polls a future on the stack of the task.
- `src/packages/crates.rs`: `Docs` reads the JSON of rustdoc and answers what a type is and has. `Gen`
  writes the modules: `taken` and `given` are how a type crosses in each direction, as a type of Saanru
  and code around `$`. `look` in `rust.rs` compiles the result and leaves out what rustc refuses.
- `src/packages/rust.rs`: `build` runs Cargo on the project with the generated crate root. Each set of
  functions has a folder of its own in `interop/rust/target/saanru`, which is only built again when
  something in it has changed. `tokio` finds the library of tokio that the crates of the project use.
- `src/raw.rs`: `length` finds the brace that closes code of another language. `give_bodies` in
  `loader.rs` puts the code of a file together, each piece at its own line, and gives an
  `extern python fn` a body that calls it.
- `src/cache.rs`: `executable` builds or finds the program that `saanru run` starts. One that is nothing but its C
  fits as long as the compiler and the C are the same. Any other also has a file `inputs` next to it.
- `src/link.rs`: `Link` is `[link]` of one package, `Linked` what all packages of a program come to on one system.
  `Make` has the commands of the last step for `run` and `build`. `traced` reads what a linker says with `-t`, and `watched` adds
  the places where it would have found a library earlier. `missing_frameworks` looks into the `.tbd` files of the SDK.
- `src/objects.rs`: `compile` gives an object file, from the cache or a new one. What Saanru offers to C is in the table
  `HEADERS`: a new header is a file in `runtime/include/` and a line there, and every source file can include it.
- `src/parts.rs`: `of` hands the functions in the C of a large program out to several files. `saanru run` and `saanru test` compile those at once
  and keep their objects, so an edit costs one or two small files and the linker. It reads C only as `codegen_c.rs` and `runtime/` write it: declarations
  that end in `;`, functions, and lines for the preprocessor. What keeps something is in one part, and so is a function with a `static` variable or one whose
  address is taken. Short functions are copied to where they are called, and one that a single function calls is compiled next to it: in parts
  `view` and layout of a program with a window ran 2.8% more instructions than in one piece. What it does not understand, or what the C
  compiler refuses, is compiled in one piece, as `saanru build` does. `SAANRU_DEBUG=1` says why, and with `SAANRU_PARTS=all` it is an error.
  It works because an edit leaves the C of other functions as it is: `codegen_c.rs` counts names anew in each function, and the place
  of an error is a number in a table of its file (`Sites` in `src/ast.rs`), so lines that move only change the tables.
- `src/inputs.rs`: `Inputs` collects files, and `same` says whether they are as they were. It goes by size and times, and by
  the content for files that were younger than two seconds. A build whose files change meanwhile is not kept.
- `src/audit.rs` reads the generated C. It relies on the names `saanru_f_*`,
  `saanru_clo_*` and `saanru_c_*`, on `saanru_fail("kind", "function", message, place)` and on calls of
  helpers that end in `"function", place`.
- `src/compute/` is a compiler of its own for `saanru compute`, with `src/split.rs` for
  recursion ([COMPUTE.md](COMPUTE.md)).

### Other commands
- `src/laws.rs`, `src/agent.rs`, `src/lock.rs`: `saanru laws`, `agent` and `lock`, see
  [LAWS.md](LAWS.md), [AGENT_EDITS.md](AGENT_EDITS.md) and [LOCK.md](LOCK.md).
- `src/fmt.rs`: `format_program(&Program, &str) -> String`.
- `src/docgen.rs`: `render(file, &Program) -> String`.
- `src/lsp.rs`: JSON parser/serializer, JSON-RPC framing, the LSP subset.
- `src/bind.rs`: `bind(header_path, src, only) -> BindResult`.
- `src/toml.rs`: `parse(text) -> Document`. Each `Entry` has its line and bytes, which
  `registry/edit.rs` needs to change one and leave the rest.
- `src/manifest.rs`: `find`, `load`, `parse`, `Manifest`, and `Dependency` with its `Origin`:
  a path, a requirement or a git repository.
- `src/flags.rs`: `COMMANDS`, the flags of each command, and `read`, which takes the
  arguments apart and refuses the rest. `USAGE` in `main.rs` has to list the same.
- `src/main.rs`: `new_package`, `watch_check`,
  `emit`/`diagnostic_code`/`json_str`, `source_snippet`.

### `src/registry/`

- `graph.rs`: `of(file)` gives the packages that a program can use, and for each the names it
  has for others. `installed(root)` lists them all. Both only read. Next to an installed
  package is a file `NAME-VERSION.sha256`; it has to be what the lock says. `linked` joins their `[link]`.
- `version.rs`: `Version`, and `Requirement` as a list of limits.
- `resolve.rs`: the search for one version of each package, with a jump back to the last choice
  that had to do with a conflict. It gets versions from the trait `Offer`.
- `project.rs`: `Sources` is the `Offer` of a project. `Project::change` does all of `install`,
  `remove` and `update`: choose, write into `.saanru/packages/new`, move into place, and at the
  end write the manifest and the lock.
- `source.rs`: a registry in a folder or a repository. `git.rs`: the cache has a bare, shallow
  repository without files; `prefetch` gets the ones that are needed by their hashes. Nothing
  is checked out, so attributes, filters and links in a repository have no effect.
- `files.rs`: what a package may hold, and its hash. Everything foreign goes through `admit`
  and `no_twins`.
- `publish.rs`: the checks, the list of files, and the copy or the commit. It compiles the sources of `[link]` once.
- `lock.rs`: `packages.lock`. `edit.rs`: changes one dependency in the text of a manifest.
- `src/packages/needs.rs`: what the packages need of npm, PyPI and crates.io. `settle` compares
  that with the files of the project and with `interop/packages.toml`, changes them with the
  native tools, and can take it back until the manifest and the lock are written.

## Invariants any change must keep

1. **The interpreter is the reference.** Every test program is compiled with the
   C backend and its output must be byte-identical to the interpreter's. After
   changing semantics, run `tests/run.sh` and fix any disagreement before
   trusting either backend.
2. **Nothing false is called proved.** `proof.rs` and `logic.rs` decide: a mistake there
   removes a check that native code needs. When unsure, forget what was known. What
   `range.rs` finds is confirmed there, except a precondition that "cannot hold" and
   what only a solver proves (`smt`), so it has to be sound too: when unsure, widen to
   "any value" and prove nothing. Never use a value's pre-branch or pre-loop interval as
   a bound unless the branch/loop logic justifies it. Verified by:
   - `tests/fail/invariant_unsound.snru` (a false contract after a loop must not be
     reported proved),
   - `tests/pass/integer_contracts.snru` + a non-strict negative check,
   - `tests/prove_fuzz.py` (random programs: proved clauses must hold on random
     inputs at run time),
   - `tests/proof_fuzz.py`, `tests/data_fuzz.py`, `tests/proofs_open.snru` and
     `tests/proofs_must_trap.snru` for the proof checker.
3. **Ownership and drops.** In the C backend every variable of an owning type
   owns exactly one heap reference. Cloning happens when a *place* is transferred
   into another owner (`owned_expr`); scope exit, assignment and `return` drop
   exactly once; drops zero the value so a second drop is a no-op. Temporaries
at borrowing positions are hoisted into per-statement frames and dropped at the
statement end, before an early return, or per iteration in loop heads.
Never hoist out of the right-hand side of `&&`/`||` (it is conditionally
evaluated) - that operand becomes a statement expression with its own frame.
A value waiting for the expression that takes it is `pending`: dropped only when
a later part of the statement leaves (`return` inside an `if` value).
   **Order.** C does not order operands or arguments, and hoisted temporaries
   run first. `order()` finds parts whose order could show: one of them `acts` and
   another one is not `still`, or two of them `may_stop` with an error. `expr()`
   puts the earlier ones into temporaries. If nothing acts, a place that is lent or
   that owns something can stay where it is, and only its indexes are looked at in
   time (`settle`, `look`): `inside` has the C of those, which are not looked at
   again. A new expression with several parts must go through `order_parts`, and
   one with a check inside of an argument, such as how far to shift, has to say so
   (`own`).
4. **Purity is conservative by default.** A call to a name that is neither a
   known Saanru function nor listed in `is_pure_builtin` is an effect: it blocks
parallelization and memoization. New effectful builtins go in
`is_effectful_builtin`.
5. **Parallelization is conservative.** Any analysis doubt falls back to a
   serial loop, which is always correct. Owning captures disable parallelization.
6. **The parser desugars, the checker types.** `for` loops and tuple `let`
   bindings are expanded in the parser so every later stage only sees `while`
and `let`.
7. **Names are qualified before checking.** The loader flattens modules;
   the rest of the compiler sees `mod::item` names. The C backend mangles all
   non-alphanumeric characters as `_<hex>_`, which is injective.
8. **Every C typedef is registered with its dependencies** (`TypeRegistry::add`
   + `deps_of`) so declaration order is always valid (including pointer and
   reference dependencies).
9. **Diagnostics carry stable codes.** `diagnostic_code` in `main.rs` derives them from
   the text of the message, so new wording can change a code; `tests/fail/codes.txt`
   holds the expected ones. JSON output (`--json`) is a documented interface (fields
   `file`, `line`, `col`, `phase`, `code`, `message`, `hint`).

## Recipes

### Adding a new type to `Type`

The Rust match exhaustiveness errors list many of the places, but not those that end in
`_ =>`. Complete list:

1. `src/ast.rs`: add the variant, extend `Display`, and `is_integer`/`is_float`
   if relevant.
2. `src/parser.rs`: parse the syntax in `parse_type`.
3. `src/loader.rs`: `rewrite_type` (qualify any name inside).
4. `src/mono.rs`: `find_param`, `subst_type`, `mono_type` if it can contain
   type parameters.
5. `src/check.rs`: `is_copy`, `is_comparable`, `validate_type`,
`type_contains`, and any type-directed logic (`unify`, `coerces_to`, `place_expr`,
`call`).
6. `src/range.rs`: `type_of_expr`, `eval`, `truth` as needed.
7. `src/share.rs` `has_handle`, if a value can lead to storage that others hold too, and
   `src/logic.rs` `is_plain`, if proofs may speak of it. Both are trusted.
8. `src/interp.rs`: `Value`, `type_name`, `render`, `coerce`, `val_eq` as needed.
9. `src/codegen_c.rs`: `ctype`, `deps_of`, `abi_ctype`, `abi_param`, `zero_value`,
`type_of`, `owns`, `clone_fn`, `drop_fn`, `eq_fn`, `render_fn`, `print_stmt`,
`coerce`, `lvalue`/`expr`.
10. `src/export.rs` `types` and `src/gpu.rs` `gtype`, if it can cross to C or the GPU.
11. `src/fmt.rs`: prints via `Type`'s `Display`.
12. `docs/SPEC.md`, `docs/STDLIB.md` if it is user-visible, plus a test in
`tests/pass/` (and an error test in `tests/fail/`).

### Adding a new expression or statement kind

Here too the places that end in `_ =>` are not reported. Look at those that ask whether
something writes, leaves or has an effect: `may_leave`, `breaks`, `collect_writes_expr`,
`written`, `aliased_in`, `acts`, `expr_mentions`.

1. `src/ast.rs`: add the variant, `children`/`children_mut` and the walkers.
2. `src/parser.rs`: parse it.
3. `src/loader.rs`: `rewrite_expr` / `rewrite_stmt`; `src/sugar.rs`: `expr` / `stmt`.
4. `src/mono.rs`: `expand_expr`/`expand_block`, `subst_expr`/`subst_block`,
`mono_types_expr`/`mono_types_block`.
5. `src/check.rs`: `expr_inner` (add `place_expr` handling if it can be an
assignment target), `method_call`/`stmt`, `always_returns`, `may_leave`, `breaks`,
`rewrite_expr`/`rewrite_block`, `expr_source`.
6. `src/range.rs`: `eval`, `truth`, `refine_comparison`, `check_calls`,
`visit_expr`, `exec_stmt_inner`, `stmt_exprs`, `for_each_stmt`,
`collect_writes_expr`/`collect_writes_stmt`, `collect_declared_block`, `replace_result`.
7. `src/proof.rs`: `eval_in` / `stmt`, and `written` and `aliased_in` if it can write to a
   variable; `src/share.rs`: `expr` / `stmt`. Both files are trusted.
8. `src/interp.rs`: `eval` / `exec_stmt`, `assign`/`lvalue` if applicable, and
`src/interp/tasks.rs`: `Walk::expr` / `Walk::stmt` if it has parts.
9. `src/codegen_c.rs`: `type_of`, `expr`/`stmt_into_inner`, `order_parts` if it has
several parts, the walkers (`collect_calls_expr`, `expr_mentions`,
`uses_root_outside_len`, `count_reads`, `acts`, `still`) and `free_vars` in `ast.rs`.
10. `src/fmt.rs`: `expr_prec` / `stmt`.
11. Tests, guide/SPEC docs.

### Adding a builtin function

1. `src/check.rs`: add the name to `BUILTINS`, with the signature that messages show,
   and to `BUILTINS_OF_ANY_TYPE` if it takes
   several types. In `call()` add a signature. Use `self.string_builtin(name, args,
   span, &[Type::Str, Type::I64], RetType)` for simple typed builtins (note it
`borrows` arguments that are not in its consume list), or write a custom arm
when types are polymorphic (like `buffer_*`, `spawn`, `format`).
   Arguments it only looks at go into `reads` in `src/sugar.rs`: there `&x` means `x`.
2. `src/interp.rs` `call_or_builtin()`: implement it for the exact value shapes;
add a pattern for both `Value::Str` and `Value::OwnedStr` (or use `str_of`) for
string arguments. If it has `str` parameters, add its positions to
`coerce_str_args`.
3. `src/codegen_c.rs`:
   - `type_of()`: return the result type for the name.
   - `call()`: lower to C. Use `borrowed_expr`/`borrowed_str_expr` for
read-only arguments, `owned_expr` for consumed/by-value arguments.
   - Add any runtime helper to `prelude()` (or to `self.closures` if it needs
generated types).
Remember that headers included in the prelude can clash with user
`extern fn` declarations.
   - Classify it: add to `is_pure_builtin` if it has no effects, or
`is_effectful_builtin` if it does (print, files, env, exec, spawn, ...).
Anything unclassified is treated as an effect.
4. `src/audit.rs` `effect_of`: add the C functions that a new helper calls, or `saanru audit`
   reports them as the effect `extern`.
5. `src/range.rs` `eval()`: optionally teach it the return range (e.g. `len`). A proof can
   use it once `call` in `src/proof.rs`, which is trusted, knows it as well.
6. Document it in `docs/SPEC.md` (Builtins table), `docs/STDLIB.md`, and `docs/AGENT.md` or
   its topic in `docs/guide/`,
and add a test in `tests/pass/` with its `.out`.

### Adding a function to the standard library

1. Edit the relevant file in `std/` (e.g. `std/vec.snru`) - it is ordinary Saanru code -
   and build the compiler again. A new module also needs `mod name;` in `std/mod.snru` and
   a line in `STD` in `src/loader.rs`. If no other module of `std` uses it, its name goes into
   `ON_DEMAND` there: then only programs with that name in them load it.
2. Add an example or a `tests/pass/*.snru` program using it, and record its output:
   `./target/release/saanru run --interp tests/pass/my_test.snru > tests/pass/my_test.out 2>&1`.
   A generic function that nothing calls is not even checked.
3. Add it to `docs/STDLIB.md`, `docs/GUIDE.md` and its topic in `docs/guide/`.
4. The suite automatically builds every pass test with both backends.

### Adding a test

- **Positive**: `tests/pass/name.snru` plus `tests/pass/name.out` with the exact expected
  output, stderr included (create with
  `saanru run --interp tests/pass/name.snru > tests/pass/name.out 2>&1`, and read it).
- **Compile error**: `tests/fail/name.snru` (any input that must fail to compile), and a
  line with its codes in `tests/fail/codes.txt`, which is sorted by name.
- **Run-time error**: `tests/runtime_fail/name.snru` (must exit 2).
- **Native-only** (C library, pointers, threads with nondeterminism): `tests/native/name.snru`
  plus `tests/native/name.out`; add `// link: <lib>` in a comment for link flags
  (the harness picks it up). The interpreter must reject such a program with exit 2.
- **Test-runner tests**: `tests/runner/*.snru` run by `saanru test` (checked by `tests/run.sh`).
- **Laws, agent edits, locks, refinements, `saanru compute`**: the script in that
  directory of `tests/`, which `tests/compute/suite.sh` runs.
- **Prover**: put functions with contracts in `tests/pass/` and add assertions in
  `tests/run.sh` on `saanru contracts` output (see the invariant/linear/integer sections).
- **More random testing**: add a template to `tests/fuzz.py` and keep the weights
  summing to 1.0 (the script checks this).

### Adding a benchmark

1. Add `benchmarks/<name>.snru`, `.py` and `.c` implementing the same algorithm and
   printing the same result.
2. Add `<name>` to `BENCHES` in `benchmarks/bench.py`.
3. Run `python3 benchmarks/bench.py <name>`; results are written to
`benchmarks/results.json`.
4. Update the tables in `docs/PERFORMANCE.md` and `docs/THESIS.md` if the
headline numbers changed.

## Testing and verification workflow

Run these after any change:

```sh
tests/run.sh -j 12                    # both backends, LSP, fmt, short runs of the fuzzers
tests/run.sh pass/hello.snru            # only the cases with this in their name
sh tests/compute/suite.sh target/release/saanru  # laws, agent edits, locks, refinements, compute
python3 tests/fuzz.py --runs 100     # more random differential testing
python3 tests/prove_fuzz.py --runs 100  # more prover soundness fuzzing
tests/linux_check.sh                 # generated C must compile and run on Linux
python3 benchmarks/bench.py          # verify benchmarks still agree and match speed
tests/leak_check.sh                  # macOS leaks --atExit over every tests/pass program (0 bytes)
tests/sanitize_check.sh              # every pass program under ASan + UBSan
python3 formal/check.py              # rules of the proof checker (needs z3-solver)
```

What each harness checks:

- **`tests/run.sh`**: `tests/pass/*.snru` against recorded `.out`; `tests/fail/*.snru`
must fail compilation; `tests/runtime_fail/*.snru` must exit 2; multi-file modules;
`SAANRU_PATH`; manifest `[link]` libraries; path dependencies; every pass program
rebuilt with the C backend and diffed against the interpreter; every native test
built/run and rejected by the interpreter; watch daemon; guide snippets; random
differential fuzzing (short run); the cached `saanru run` (reuse, edits, damaged
entries, races, missing compiler); `stdin_read_all`; `saanru test` runner;
exit-status parity; prover soundness fuzzing (short run); formatter idempotence
and behaviour preservation; loop invariants; proof explanations and JSON schema;
linear/integer proving with negative checks; modular preconditions; bounds/overflow
check elimination; LSP session; `saanru bind`; `saanru doc`; `--json`
diagnostics; targets. What it cannot test on a machine it lists at the end, and with
`SAANRU_REQUIRE_ALL=1`, as in CI, that is a failure.
- **`tests/compute/suite.sh`**: what `tests/run.sh` leaves out: laws, agent edits, locks,
  refinements, `saanru compute` with its evidence and host languages, and the CPU pool.
  `--metal` adds the tests that need an Apple GPU.
- **`tests/compute/branches.py`, `tests/compute/fuzz.py`**: maps with branches, `min` and
  `max`, and random maps, against references in Python: `--eval`, the replayed
  certificate, the interpreter and built programs. The first also has the text of every
  refusal.
- **`tests/fuzz.py`**: generates terminating programs from 18 templates and requires
  identical output and exit status from both backends.
- **`tests/state_fuzz.py`**: random loops, borrows, casts and narrow integers. The
  interpreter, which keeps every check, against native code under ASan + UBSan.
- **`tests/ui_fuzz.py`**: random `ui { }` with components, branches and rows, and random events. The
  script works out what the window has to show after each one, for the interpreter and for native
  code under ASan + UBSan. An event that leaves the model as it was must change no element.
- **`tests/ui/css_compare.py`**: random trees of boxes, laid out by `std/ui/layout.snru` and by Chrome or
  Chromium, with a font that `font.py` makes. A tree that differs is made smaller first. With `--save` it keeps
  the trees that are right for `tests/run.sh`, which needs no browser. With `--sticky` they are boxes that scroll,
  with some in them that are `position: sticky`, and go through a whole `ui { }`. With `--shapes` it is about where
  the pointer finds a box with a `clip-path`.
- **`tests/ui/class_compare.py`**: random elements with random classes of `tests/ui/tailwind.css`, as a
  program and as a page in Chrome or Chromium: places, colors, borders, corners, shadows and texts,
  also in states such as `:hover`. `tailwind_classes.py` says how that file was made. With `--page` it
  compares the page in `page.py`, whose `page.css` comes from `saanru ui css`.
- **`tests/fault_test.py`**: the test programs and random ones, where one check, call or wait after
  the other fails although nothing is wrong. After each error the bytes in use, the open files and the
  objects of Python or JavaScript have to be what they were. `--keep DIR` keeps the C, with the questions
  in it. `tests/run.sh` tries few places in few programs, CI all programs.
- **`tests/assign_fuzz.py`**: facts that the prover carries across assignments. What is
  called proved is evaluated in Python for every run.
- **`tests/literal_fuzz.py`**: random integer literals in tuples, arrays, branches and
  arguments, next to values that decide their type. The script works out the types and the
  values: `check` must refuse what does not fit and accept the rest, and both backends
  must print what is predicted. For type parameters it accepts either answer where a
  literal inside of a value comes before the use that decides.
- **`tests/vec_model.py`, `tests/map_model.py`, `tests/tree_model.py`**: `Vec` against a
  Python list, `Map` and `Set` with keys and values of many types against a dict, recursive
  enums against tuples. `vec_model.py --callbacks` is mostly about the methods that take a function.
- **`tests/hash_test.py`**: `std::hash` against the hashlib of Python.
- **`tests/pattern_model.py`**: random patterns for random enums, structs and tuples in `match`, `if let` and `let`
  against a model in Python: the arm that runs, what its names stand for, the guards that are asked, the arms
  that `check` calls unreachable, and the values that it calls missing.
- **`tests/real_test.py`**: the programs of `benchmarks/real`. Their files, packed data and
  requests are random or broken, and the versions in C and Rust get the same ones.
- **`tests/libc_check.py`**: asks the C compiler whether each type in `src/libc.rs` is the
  one in the header, and compiles a program that has all of the functions.
- **`tests/registry_test.py`**: packages from folders and from bare git repositories in a
  temporary folder: every kind of dependency, versions, conflicts, types shared between
  packages, the lock and the cache, publishing, two runs at once, and registries that try to
  get out of their folder.
- **`tests/format_model.py`**: values with random layouts in `f"..."` and `format`, templates with braces that say
  nothing, and random programs that add texts to each other, against Python.
- **`tests/text_model.py`**: the methods of `String`, `std::path` and `std::json` against
  Python, on texts with characters of one to four bytes, and the time for a long text. The methods
  also on bytes that are not all UTF-8, and where a slice of those stops.
- **`tests/data_fuzz.py`**: random functions over trees, and random code with claims about
  them. What is not proved is taken out, the rest has to hold in the interpreter.
- **`tests/proof_fuzz.py`**: random functions whose proved checks still run in the
  interpreter, which reports "wrong proof" when one fails. `SAANRU_WILD_GUESSES=<seed>`
  makes the compiler offer its own checker wrong facts. When you change `proof.rs`,
  also break it on purpose and see that this, `cargo test` or
  `tests/proofs_must_trap.snru` notices.
- **`tests/watch_test.py`**: `check --watch` prints what `check` prints, for every policy
  and kind of change.
- **`tests/cli_test.py`**: every command refuses flags it does not know and values that are
  missing, the usage text lists the flags there are, arguments reach the program byte for byte,
  names that are not UTF-8 are refused, and `saanru run` says why it interprets.
  `linked_programs` changes everything that goes into a program with `[link]`, and counts the calls of
  the C compiler.
- **`tests/parts_test.py`**: after an edit only the parts are compiled that it changes, every variable of a program is in one of its objects,
  and a C compiler that refuses a part gets the program in one piece. With `--all` each program of `tests/` prints in parts
  what it prints in one piece. `tests/run.sh` has a case for each of `tests/pass`, which are too small to have parts otherwise.
- **`tests/link_fuzz.py`**: `saanru run` prints what the files say now after each random change of a source file, a header, a
  library or a flag, also when the new file has the length and the time of the old one. Without a change it needs no C compiler.
- **`tests/names_test.py`**: the signatures of the builtins hold, a wrong name gets the
  closest ones, names and syntax of other languages get advice that compiles (`ELSEWHERE`
  and `syntax` in `suggest.rs`), and a collection whose uses disagree gets both places.
- **`tests/net_test.py`**: sockets, TLS, the web server, WebSockets and clients against those of
  Python on 127.0.0.1: every limit and every rule for requests, workers and signals, broken
  requests against a second reader in Python, and the program in `examples/web`. `--short` is
  what `tests/run.sh` runs.
- **`tests/web/net.py`**: `net.snru` asks `tests/net/app.snru` as a native program, in Node.js and in Chrome, and prints the same: methods,
  bytes, streams, timeouts, 100 requests at once, a task that is stopped, and WebSockets with how they end. What only a page does in
  another way is a list in the script. Then what is refused with its place, a page that was built twice behind a server that says nothing
  about caches, and `examples/web/notes` with clicks. `--measure` compares it with plain JavaScript.
- **`tests/stream_test.py`**: random texts, read by random calls of `Reader`, `read_line` and
  `stdin_read_all` from a file, from stdin and from a slow pipe, against a model in Python. Half of them are
  not all UTF-8. Then what goes on while a program waits for input, who gets which line when several tasks or
  threads read, and when a file is closed, which the test finds out by writing to it. At last the
  date tool of `benchmarks/packages` with a small and a large log: the same output as with the whole file in
  memory, in no more memory for the large one, and not much slower.
- **`tests/files_test.py`**: programs with `std::dirs`, `std::settings` and `std::fs`, interpreted and native, each in a home folder of its
  own. It looks at the rights of what they make, reads random settings and spoiled ones and compares with `json` of Python, and ends programs in
  the middle of `save`: native ones after each step of it, with a header that turns that function of C into a `kill`, both with a disk that
  takes only half of the file, and both at any moment. The old or the new settings have to be there, all of them.
- **`tests/follow_test.py`**: `std::fs::watch`. It makes, writes, moves and removes files and folders at random. The program prints what it is
  told, and a list that is made of nothing else has to have the same names as the folder in the end. Then 10,000 files while it listens, while
  it is stopped, and while it does something else, which has to end in a `Reread`. At last 60 watchers that end while a task waits, and what is
  left of them.
- **`tests/order_fuzz.py`**: random statements in which several parts fail, each in a way of its own, or
  print something. Both backends have to stop with the same error at the same place, one statement for each
  run of a program and all of them inside of `attempt`. On a Mac it finds less than on Linux with x86-64,
  where GCC begins with the last argument of a call.
- **`tests/u64_model.py`**: random arithmetic of `u64` with every kind of integer, against
  Python's exact numbers: the same values and the same traps from both backends, and no
  proof about a check that fails.
- **`tests/f32_model.py`**: random `f32` arithmetic against Python, bit for bit.
- **`tests/float_model.py`**: floats as text and texts as floats against Python: powers of
  two, halves, numbers near the limits, long texts between two floats, and texts that are
  none. Some long ones make the `strtod` of macOS 27 end the process, so it gets 19 digits
  at most.
- **`tests/library/retain_host.c`**: calls that fail in many ways, thousands of times;
  the bytes in use must not grow.
- **`tests/assert_fuzz.py`**: random functions and recursion with asserts, `/`, `%`
  and `decreases`. An assert that is called proved must hold for every input tried.
  It catches off-by-one mistakes planted in the kernel's rules for division.
- **`tests/gpu/fuzz.py`**: random recursive programs run as the state machine for the GPU,
  see [GPU.md](GPU.md).
- **`tests/recursion/fuzz.py`**: random recursive programs. A `--parallel` build must
  print what the serial one prints, and stop at the same error.
- **`tests/race_fuzz.py`**: random programs with threads or `--parallel` loops over
  shared storage, against the interpreter and under ThreadSanitizer.
- **`tests/task_fuzz.py`**: random programs whose tasks start others, wait for them, for
  channels, for ports and for timers, use variables of others, give tasks to each other, fail and clean
  up. Both backends have to print the same and end with the same error. With `--web` such
  programs, without threads, also run in Node.js as in a page, which needs `WASI_SDK_PATH`.
- **`tests/prove_fuzz.py`**: generates random functions with contracts, reads
which clauses the compiler reports as `proved`, then runs the compiled program
on random inputs and fails if any proved clause is violated.
- **`tests/linux_check.sh`**: emits C for all pass tests and native tests, then
compiles and runs them inside a Debian container, for the machine Docker runs on, with
`gcc -std=c11 -O2`, comparing outputs with the host.
- **`tests/sanitize_check.sh`**: builds every `tests/pass` program with the C
  backend under `-fsanitize=address,undefined`, runs it, and requires the
output to match the recorded `.out` with no sanitizer report.
`heap_free.snru` and `heap_free_errors.snru`
  (an RSS threshold) are skipped because sanitizer overhead makes it meaningless.
  The same for the programs of `tests/native` with tasks, C, Python, Rust and, on Linux,
  JavaScript. Those run with `detect_stack_use_after_return=1`: Node.js goes on while a
  function that it called waits, so what still points into the stack of that call is the
  likely mistake, and without the option it only crashes on some processors.
- **`tests/guide_check.py`**: compiles every complete program embedded in the files of
  its list `DOCS`: the README, the guides and references for users, this file and the
  agent skill, and of `docs/guide/`. Blocks containing `fragment` are skipped; those marked
  `saanru proved`, `saanru error CODE` or `saanru map NAME` have to be proved, rejected with
  that code, or accepted by `saanru compute`. It does what the topics `ffi` and `lib` say,
  with `tests/guide/shop.c`, and fails when `docs/AGENT.md` and `SKILL.md` together are
  longer than 9,000 bytes or a topic is longer than 2,500.
- **`tests/lsp_test.py`**: drives `saanru lsp` with framed JSON-RPC messages.
- **`tests/audit_check.py`**: every run-time error that the test programs stop with must
  be among the places `saanru audit` lists.
- **`formal/check.py`, `formal/test_guards.py`**: Z3 checks of the proof checker's rules
  for linear facts, see [FORMAL.md](FORMAL.md).

## Common failure modes and debugging

- `error[E_CODEGEN]` - the C backend found an unsupported construct.
- ``error: `cc` failed`` - it generated invalid C, or a library is missing.
Emit the C with `--emit-c /tmp/out.c`, inspect it, and compile with
`cc -std=c11 -O0 -g /tmp/out.c -lm -o /tmp/out` to get precise line numbers, with `-fexceptions` if the program uses
`attempt`.
- Backends disagree - run the failing program with both
  `./target/release/saanru run --interp x.snru` and `./target/release/saanru build x.snru -o /tmp/x && /tmp/x`
  (`saanru run` without `--interp` is native code as well).
Check that a Value variant conversion or ownership rule differs.
The differential fuzzer prints the program that failed; the same `--seed` makes it again.
- `wrong proof: ...` from the interpreter - the proof checker accepted a proof that is
  false. Native code runs without that check.
- A contract that should be proved is only `runtime-checked` - check the rule with
  `saanru contracts x.snru`; try `--json`; add loop invariants for loops; remember
  non-strict assumptions do not imply strict conclusions.
  For nonlinear arithmetic, set `SAANRU_SMT=/path/to/z3` (or have `z3` on
  `PATH`); the rule then reports `proved: smt`.
- A memory leak - run `leaks --atExit -- /tmp/program` on a native build; look for
  missing drops (temporaries at borrowing positions, values consumed inside
`&&`/`||`, etc.).
- Hangs in generated code - a loop condition with a temporary that was hoisted
  (hoisting is disabled for loop conditions) or an unbounded loop; check
`--emit-c` output.
- Parallelization not happening - check the conditions listed in
  `docs/PERFORMANCE.md` (effects, owning captures, writes outside the allowed
  patterns); `--emit-c` and grep for `pthread_create`.

## Code conventions

- The compiler must remain dependency-free (`Cargo.toml` has no `[dependencies]`).
- Rust 2021, single binary.
- Diagnostics are `CheckError { span, msg }`; the exit code is 1 for compile errors
  and 2 for runtime errors.
- Keep the two backends in lockstep: change both or neither.
- Prefer explicit, conservative analysis over clever heuristics that could prove
  something false.
