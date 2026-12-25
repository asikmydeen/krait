# Interop: using other languages from Krait

Krait can install a library from PyPI, npm or crates.io and call it inside a
native executable. The project uses the package manager, dependency resolver
and build conventions of each ecosystem. The C ABI also supports independently
built libraries and embedded runtimes.

| Language | In-process | Child process | How |
|---|---|---|---|
| C | yes (native) | - | `extern fn` + `--link` / `[link] libs` |
| Rust | `extern rust fn` or a hand-written adapter | - | Cargo library with a C ABI wrapper |
| C++, Zig, Swift, Go (`//export`) | yes (native) | - | export a C ABI and link, as for C |
| Python | `std::py::call`, `std::py::embed_*` | `std::py::run*` on both backends | embedded CPython, or a child Python process |
| Node.js | `std::node::call`, `std::node::embed_*` | `std::node::run*` on both backends | embedded Node/V8, or a child Node process |
| other languages | via their C API | any runtime with a CLI | same mechanisms |

"Native" means `krait run` or `krait build` (the C backend); both take
`--link`. The interpreter (`krait run --interp`) cannot call arbitrary C functions, but child-process interop works in both
backends because it is built on `exec`.

A complete guide to plain C interop is in [FFI.md](FFI.md).

## Installing and calling packages

Create a project and install one dependency from each ecosystem.

```sh
krait new demo
cd demo
krait install pypi 'packaging==24.2'
krait install npm lodash@4.17.21
krait install rust 'libm@=0.2.15'
```

Put this program in `src/main.kr` and run `krait run`. The same source works
with `krait build` and native `krait test`.

```krait
mod std;
use std::result::Result;

extern rust fn hypotenuse(x: f64, y: f64) -> f64 = libm::hypot;

fn main() -> Result<(), String> {
    println(std::py::call("packaging.utils", "canonicalize_name", "[\"My_Package\"]")?);
    println(std::node::call("lodash", "camelCase", "[\"hello krait\"]")?);
    println(hypotenuse(3.0, 4.0));
    Result::Ok(())
}
```

```text
"my-package"
"helloKrait"
5.000000
```

| Source | Project files to commit | Native build and runtime |
|---|---|---|
| PyPI | `interop/python/requirements.txt` and any project-local wheels it names | pip installs into `.krait/python`. The compiler asks that interpreter for its headers, shared libpython and module directories. |
| npm | `interop/npm/package.json`, `package-lock.json` beside it and any project-local package inputs | npm installs under `interop/npm/node_modules`. The compiler builds the bundled C++ shim against the selected libnode. Node resolves packages from the project's npm manifest. |
| Cargo | `interop/rust/Cargo.toml`, `Cargo.lock`, `krait.rs`, `src/lib.rs` under the same directory, and local crate sources | Cargo builds a static library containing the generated wrappers and any adapters you wrote. The C linker uses the archive and the native libraries reported by rustc. |

`krait install` restores all saved dependencies. `krait install pypi`,
`krait install npm` and `krait install rust` restore one ecosystem. npm uses
`npm ci` when a lock is present. Cargo fetches the locked graph, and the
subsequent native build uses Cargo's frozen mode. pip resolves the recorded
requirements. For reproducible Python builds, pin transitive versions and
provide the same wheel set for the target platform.

The generated Cargo manifest uses `interop/rust/krait.rs` as its library
entry. Keep that entry when adding features or dependencies to the manifest.
It includes your project adapters from `src/lib.rs` and the wrappers for the
Rust functions the Krait program calls.

### What crosses the call boundary

- Python and Node take a JSON array of positional arguments. An empty array
  calls a function with no arguments. The package name, dotted member path
  and arguments are passed as data. A successful result is serialized JSON.
  A missing export, raised exception or conversion failure becomes
  `Result::Err`. State and imported modules persist across calls. JSON values
  are copied. To keep a foreign object alive, a module can own it and expose
  functions that operate on it.
- Python uses the importable module name, which may differ from the PyPI
  distribution name. A dotted member such as `Class.method` can name a static
  method. For Python-specific objects, keyword arguments or a binary interface,
  expose a small Python function that translates them. Coroutine results are
  awaited on the calling thread, which must have no active asyncio event loop.
  A Python host loading a Krait shared library must use a matching CPython ABI.
  Both share the interpreter's cache of imported modules.
- Node accepts scoped packages and exported subpaths. An empty member calls a
  callable module or its default export. A dotted member preserves the receiver
  for method calls. The bridge loads CommonJS and ES modules, including
  import-only exports and top-level await. It drives Node's event loop until
  the returned promise settles. A rejection becomes `Err`, as does a pending
  promise with no remaining event-loop work. Krait calls into this Node runtime
  one at a time. Background JavaScript work progresses while a call drives the
  loop. Arguments and results use JavaScript's JSON number precision.
- Rust bindings take fixed-width numbers and booleans, and may return any
  of those or unit. Rust checks the named function and its types during the
  native build. Rust's native ABI is unstable, and a generic function needs
  a concrete instantiation. Compiling the wrapper alongside the dependency
  lets rustc select that instantiation while C sees a fixed signature. Krait
  accepts ordinary Cargo libraries and can rebuild `staticlib` and `cdylib`
  crates from source. For a crate that ships only a Rust `dylib`, its Cargo
  library target must also provide an `rlib` before Krait can link it.
  A library with Rust-specific types, ownership, callbacks or
  error types can expose a project-owned `extern "C"` function in
  `interop/rust/src/lib.rs`. Declare it with `extern fn` in Krait. Catch
  panics in the Rust adapter when a call must recover from one.

For example, an adapter can use a crate's own types internally and expose a
single boolean to Krait. After `krait install rust chrono@0.4`, add this to
`interop/rust/src/lib.rs`.

```rust
#[unsafe(no_mangle)]
pub extern "C" fn valid_date(year: i32, month: u32, day: u32) -> bool {
    chrono::NaiveDate::from_ymd_opt(year, month, day).is_some()
}
```

```krait
extern fn valid_date(year: i32, month: u32, day: u32) -> bool;

fn main() {
    println(valid_date(2024, 2, 29), valid_date(2025, 2, 29));
}
```

### Toolchains and deployment

Native package calls run on macOS or Linux. CPython needs venv, pip, matching
development headers and a shared libpython. Node needs npm, a C++20 compiler,
the Node headers and a matching shared libnode. A standalone Node executable
can run JavaScript while lacking those embedding files. On Debian/Ubuntu the
development packages include `python3-venv`, `python3-dev` and `libnode-dev`.
On macOS Homebrew provides shared Node and CPython builds. Use
`KRAIT_NODE_PREFIX` to select a Node installation. Rust needs Cargo, rustc and
any native prerequisites of the selected crate. Native npm addons and Python
extensions must match the embedded runtime's ABI.

Keep `.krait/`, `interop/npm/node_modules/` and `interop/rust/target/`
out of source control. npm or pip may run package installation code, and
Cargo may run build scripts, with the permissions of the developer or CI job.

An executable can start from a different working directory. Python and Node
still load the runtime and packages at their configured locations. Restore
dependencies and rebuild after moving the project or deploying to another
host. Embedded Python and Node require a dynamically linked host build.
Rust code is linked into the executable, and crates may add shared system
dependencies of their own.

As with other externally linked programs, `krait run` relinks so changes to
libraries take effect. For repeated launches of the same build, use the
executable from `krait build`.

`krait check` checks Krait declarations and call sites. Cargo validates Rust
bindings at link preparation time. Python and Node resolve names and check
arguments at runtime. Package calls are native extern effects, so the interpreter
reports its usual foreign-function error if it reaches one. The existing
`run*` helpers below still invoke child runtimes using their own environment.

Krait proofs cover the Krait side of a call. A foreign runtime or native
extension shares the process and can terminate it, including by explicitly
exiting. Ordinary Python exceptions and rejected JavaScript promises travel
back through the `Result` interface.

## Calling Krait from other languages

`krait build geo.kr --lib` writes `geo.dylib` (`libgeo.so` on Linux), `geo.h` and
`geo.py`, so C, C++, Rust, Python and anything else with a C FFI can call it:

```krait
// geo.kr
/// Area of a rectangle.
fn area(w: i32, h: i32) -> i64 requires { w >= 0 } { w as i64 * h as i64 }

fn main() {}
```

```python
import geo
geo.area(3, 4)      # 12
geo.area(-1, 4)     # raises geo.KraitError: contract in `area`: ...
```

- Exported: every non-generic function of the root file whose parameters and
  result are numbers, `bool`, `str`, `String` or buffers of numbers (below).
  Others are listed as notes, or are an error with `--strict-exports`. Functions
  of modules stay inside. `main` is optional. In C, `area` is `geo_area`.
- A run-time error does not end the host. The C function returns zero and
  `geo_error()` gives the message; it is NULL after a call that worked.
- A call owns the memory it allocates. When it fails, all of it is freed before the
  call returns, or, if threads it started still run, when the last of them ends.
  Not included is what the program got from C itself: a database handle, a file, a
  Python object. Close those before an operation that may fail.
- C frees returned strings with `geo_free`; the Python module does it itself.
- Text ends at the first NUL. Pass bytes as `&Buffer<u8>`.
- A failed call waits for the threads it lent something to, before it returns.
- An error inside a thread the library `spawn`ed still ends the process, and
  so does running out of stack.

### Linking a program with the library

```sh
cc host.c geo.dylib -o host                      # macOS
cc host.c "$PWD/libgeo.so" -o host               # Linux: with the whole path
rustc host.rs -C link-arg=geo.dylib              # Rust, the same way
```

The program starts from any folder. It finds the library by the whole path, which on macOS
is in the library and on Linux is what the linker was given. A `./libgeo.so` would only
work from the folder it is in.

So neither can move. To put both into one folder, wherever that will be, give the library
a name without a path, and let the program look next to itself:

```sh
krait build geo.kr --lib --cc-flags "-install_name @rpath/geo.dylib"    # macOS
cc host.c geo.dylib -Wl,-rpath,@executable_path -o host

krait build geo.kr --lib --cc-flags "-Wl,-soname,libgeo.so"             # Linux
cc host.c ./libgeo.so -Wl,-rpath,'$ORIGIN' -o host
```

A library that is built already gets such a name with
`install_name_tool -id @rpath/geo.dylib geo.dylib` on macOS, and with `patchelf --set-soname`
on Linux. `geo.py` loads the library that is next to it, and needs none of this.

### Buffers

A `Buffer` of `i8`..`i64`, `u8`..`u64`, `f32` or `f64` crosses as a pointer and a count:

| Krait | C | Python |
|---|---|---|
| `b: &Buffer<u8>` | `const uint8_t *b, int64_t b_len` | anything with the buffer protocol: `bytes`, `bytearray`, `memoryview`, `array`, NumPy |
| `b: &mut Buffer<u8>` | `uint8_t *b, int64_t b_len` | the same, when writable |
| `b: Buffer<u8>` | `const uint8_t *b, int64_t b_len`, copied | the same |
| returns `Buffer<T>` or `Vec<T>` | `T*`, with the count in `int64_t *result_len`; free it with `geo_free` | `bytes` for `u8`, else `array.array` |

- The caller's memory is used in place when nothing the function calls could
  keep, free or replace a buffer of that type, which the compiler checks.
  Otherwise the function works on a copy, and a `&mut` copy is written back.
  Copies of read-only Python memory other than `bytes` are made too.
- A null pointer with a length, a negative length and unaligned memory are
  errors. That the memory is as long as the count says is up to the C caller.
- Buffers that are written to must not overlap others, or change during the
  call. After a failed call their contents are unspecified.
- Running out of memory is an error like others: `geo_error()` says so.

[examples/csv](../examples/csv/README.md) is a complete library that streams
files through its caller's memory.

## Rust libraries (C ABI, native)

A crate that already exports C symbols can be installed directly. From a
Krait project, `krait install rust ../path/to/krait/examples/rustlib` installs
the repository's static-library example. Its existing `extern fn` declarations
work with `krait run` and `krait build` without manual link flags. Cargo builds
the dependency from source and Krait links its exports into the program.

To build or link the library independently, expose functions with the C ABI.

```rust
// examples/rustlib/src/lib.rs
#[no_mangle]
pub extern "C" fn krait_rust_add(a: i64, b: i64) -> i64 {
    a + b
}
```

```toml
# examples/rustlib/Cargo.toml
[lib]
crate-type = ["staticlib"]
```

```krait
extern fn krait_rust_add(a: i64, b: i64) -> i64;

fn main() {
    println(krait_rust_add(2, 40));
}
```

```sh
(cd examples/rustlib && cargo build --release)
krait build examples/native/interop_rust.kr -o /tmp/interop_rust \
    --link krait_rustlib --cc-flags "-Lexamples/rustlib/target/release"
/tmp/interop_rust
```

`examples/native/interop_rust.kr` calls the library. `tests/native/rustlib.kr`
also checks full-width unsigned values and an extern struct.

The same works for C++ (`extern "C"`), Zig (`export fn`), Swift
(`@_cdecl`), Go (`//export` with cgo) and Objective-C.

## Python in-process (`std::py::embed_*`, native)

The compiler calls libpython directly through `extern fn` declarations in
`std/py.kr`. No child process is started; the Python interpreter lives inside
the Krait process.

| Function | Meaning |
|---|---|
| `std::py::embed_start() -> bool` | start CPython once; true when it is running |
| `std::py::embed_eval(expr: str) -> String` | evaluate a Python expression in `__main__`, return `str(result)` |
| `std::py::embed_run(code: str) -> String` | run Python statements in `__main__` and return everything printed to stdout |
| `std::py::embed_version() -> String` | version string of the embedded CPython |
| `std::py::embed_shutdown() -> i64` | `Py_FinalizeEx()` (0 on success) |

```krait
mod std;

fn main() {
    println(std::py::embed_start());
    println(std::py::embed_eval("6 * 7"));
    println(str_trim(std::py::embed_run("import math\nprint(math.sqrt(144))")));
    std::py::embed_run("greeting = 'hello from embedded python'");
    println(std::py::embed_eval("greeting"));
}
```

Output:

```
true
42
12.0
hello from embedded python
```

Build: link against libpython. `python3-config --embed --ldflags` prints the
right flags; on this machine (Homebrew Python 3.15):

```sh
krait build tests/native/pyembed.kr -o /tmp/pyembed \
    --link python3.15 \
    --cc-flags "-L/opt/homebrew/opt/python@3.15/Frameworks/Python.framework/Versions/3.15/lib -ldl -framework CoreFoundation"
/tmp/pyembed
```

Notes:

- State persists between calls because `embed_eval`/`embed_run` use the
  `__main__` module's namespace.
- `embed_run` captures stdout by installing a `StringIO` as `sys.stdout` for
  the duration of the call.
- Errors in Python are printed as a traceback on stderr (the embedded
  interpreter's stdout is returned as far as it got).
- This is native-only: the interpreter cannot call these externs.
- When mixing the low-level `embed_*` API and package calls across threads,
  call `embed_start()` on the main thread before starting workers. The GIL
  protects individual Python calls. Finalize only after all callers finish.
  When a Python host loads a Krait shared library, the host owns finalization.

Official reference: [Embedding Python in Another
Application](https://docs.python.org/3/extending/embedding.html) and the
[Python/C API](https://docs.python.org/3/c-api/index.html). The functions used
are `Py_Initialize`, `Py_IsInitialized`, `PyRun_StringFlags`,
`PyRun_SimpleStringFlags`, `PyImport_AddModule`, `PyModule_GetDict`,
`PyUnicode_FromString`, `PyDict_SetItemString`, `PyObject_Str`,
`PyUnicode_AsUTF8`, `Py_DecRef`, `PyErr_Print`, `PyErr_Clear`, `Py_GetVersion`
and `Py_FinalizeEx`.

## Python as a child process (`std::py::run*`, both backends)

| Function | Meaning |
|---|---|
| `std::py::run(code: str) -> String` | run `python3 -c <code>`, return stdout |
| `std::py::run_with_input(code: str, input: String) -> String` | same, with `input` on stdin |
| `std::py::run_file(path: str) -> String` | run `python3 <path>`, return stdout |
| `std::py::shell_quote(s: str) -> String` | POSIX single-quote quoting |

```krait
mod std;

fn main() {
    let out = std::py::run("import json; print(json.dumps({\"a\": 1, \"b\": [2, 3]}))");
    println(str_trim(out));
    let echoed = std::py::run_with_input("import sys; print(sys.stdin.read().upper())", str_from("hello from krait"));
    println(str_trim(echoed));
}
```

Output (identical in the interpreter and the native build):

```
{"a": 1, "b": [2, 3]}
HELLO FROM KRAIT
```

This starts one `python3` process per call and needs `python3` on `PATH`.
Tested by `tests/pass/interop_py.kr`.

## Node.js in-process (`std::node::embed_*`, native)

Node.js exposes a C++ embedder API. `examples/nodelib/node_shim.cc` wraps it
in a small C API (`krait_node_start`, `krait_node_run`, `krait_node_version`,
`krait_node_stop`) and `std/node.kr` declares them:

| Function | Meaning |
|---|---|
| `std::node::embed_start() -> bool` | start the embedded Node.js runtime once |
| `std::node::embed_run(code: str) -> String` | run JavaScript and return what it wrote to stdout, plus the last expression's value |
| `std::node::embed_version() -> String` | version string of the embedded V8 |
| `std::node::embed_stop() -> i64` | stop the runtime (0 on success) |

```krait
mod std;

fn main() {
    println(std::node::embed_start());
    println(str_trim(std::node::embed_run("console.log('hello from embedded node', 6 * 7)")));
    println(str_trim(std::node::embed_run("globalThis.x = 5; console.log('set')")));
    println(str_trim(std::node::embed_run("console.log(JSON.stringify({a: x, b: [1, 2]}))")));
    println(str_trim(std::node::embed_run("1 + 2")));
    println(std::node::embed_stop());
}
```

Output:

```
true
hello from embedded node 42
set
{"a":5,"b":[1,2]}
3
0
```

Build the shim and link it (this machine has Homebrew Node 26.14.0 with
`libnode.147.dylib`):

```sh
cd examples/nodelib
c++ -std=c++20 -I/opt/homebrew/opt/node/include/node -fPIC -c node_shim.cc -o node_shim.o
ar rcs libkraitnode.a node_shim.o
cd ../..
krait build tests/native/nodeembed.kr -o /tmp/nodeembed \
    --cc-flags "-Lexamples/nodelib -lkraitnode /opt/homebrew/opt/node/lib/libnode.147.dylib -lc++ -L/opt/homebrew/lib"
/tmp/nodeembed
```

Notes:

- Node's embedder API is C++20 and V8-based; the shim is C++ while Krait's
  generated code is C11.
That is why the shim exists.
- Node's documentation warns that embedder API breaking changes may occur on
  each semver-major Node release.
Pin the Node version your binary is built with.
- `embed_run` captures stdout by replacing `process.stdout.write` for the
  duration of the call; `require`, `node:vm` and the rest of Node's built-in
  modules are available.
- This is native-only; the interpreter cannot call these externs.

Official reference: [C++ embedder API | Node.js](https://nodejs.org/api/embedding.html)
and `node.h` in the Node.js source tree.

## Node.js as a child process (`std::node::run*`, both backends)

| Function | Meaning |
|---|---|
| `std::node::run(code: str) -> String` | run `node -e <code>`, return stdout |
| `std::node::run_with_input(code: str, input: String) -> String` | same, with `input` on stdin |
| `std::node::run_file(path: str) -> String` | run `node <path>`, return stdout |

```krait
mod std;

fn main() {
    let out = std::node::run("console.log(JSON.stringify({a: 1, b: [2, 3]}))");
    println(str_trim(out));
}
```

Output (identical in both backends):

```
{"a":1,"b":[2,3]}
```

Tested by `tests/pass/interop_node.kr`.

## Exchanging data

- Between Krait and embedded Python/Node you exchange text: `embed_eval`/
  `embed_run` return strings; `std::json` parses flat JSON objects and
  `int_to_str`/`str_parse_int` convert numbers.
- Between Krait and C you pass scalars, `CStr`, `Ptr`, `extern struct`
  references, and receive callbacks.
See [FFI.md](FFI.md).

## Memory and thread safety

Measured facts about the interop paths:

**Krait-side memory.**
- `String`, `CStr`, `Buffer` and closure environments are reference-counted and
  dropped deterministically (scope exit, assignment, `return`); temporaries at
borrowing positions, `Vec` indexing temporaries, `String` arguments bound to
`str` parameters and discarded statement results are dropped too.
- `tests/leak_check.sh` builds every program in `tests/pass` with the C backend
  and runs it under macOS `leaks --atExit`: all 78 programs report
0 leaked bytes.
The native FFI tests (`sqlite3`, `sqlite_cb`, `sqlite_cb_inline`,
`cstruct`, `rustlib`, `pyembed`, `nodeembed`) and `examples/wordfreq.kr` also
report 0 leaked bytes.
- Results returned by embedded Python/Node (`embed_eval`, `embed_run`) are
  copied into Krait strings before the runtime's object is released, so Krait
  never holds a dangling pointer.
- Leak checks (`leaks --atExit`) report **0 leaked bytes** for:
`tests/native/pyembed.kr`, `tests/native/nodeembed.kr`,
`tests/pass/interop_py.kr`, `tests/pass/interop_node.kr`,
`tests/native/rustlib.kr`, `tests/native/sqlite3.kr`,
`tests/native/sqlite_cb.kr`, `tests/native/cstruct.kr`.
- A discarded owning call result used to leak (e.g.
`std::py::embed_run(x);` as a statement).
The codegen now drops such results.
- Passing a fresh `String` temporary or a `String` variable to a user function's
`str` parameter used to leak (the clone was never dropped).
`owned_expr` now
only clones when the target takes ownership, and hoists/drops temporaries for
borrowing targets.
`Vec` element reads (`v[i]`, an owned copy) are treated as
temporaries by `borrowed_expr`, and `str_from` / `format` arguments are hoisted
the same way.

**Embedded Python (in-process).**
- `embed_start()` calls `Py_Initialize()`, installs the `__krait_run__` helper
and then releases the GIL with `PyEval_SaveThread()`.
Every `embed_eval` / `embed_run` / `embed_version` call acquires the GIL with
`PyGILState_Ensure()` and releases it afterwards, so calls from several Krait
threads are serialized by the GIL and are safe.
Verified: calling `embed_eval` from a spawned thread plus the main thread works.
- Call `embed_start()` and `embed_shutdown()` from one thread (typically the main
thread).
Do not call any `embed_*` function after `embed_shutdown()`: CPython is
torn down at that point.
Embedded Python's own allocations are held until `embed_shutdown()` (or process
exit).
- The globals dict keeps `__krait_src__` pointing at the last code string
(one string, not growing).

**Embedded Node.js (in-process).**
- Each call takes a V8 `Locker` on the isolate, `embed_start()`/`embed_stop()`
are guarded by a mutex, and the returned text lives in a thread-local buffer
until the same thread's next call.
Concurrent calls from several Krait threads work.
Verified similarly.
- The Node environment keeps its memory until `embed_stop()` or process exit.
Call it at most once at the end and do not use `embed_*` afterwards.
- Node's embedder API is unstable across semver-major Node versions; build
the shim and the Krait program against the same Node installation.

**Child-process bridges (`std::py::run*`, `std::node::run*`).**
- One child process per call.
The input of `run_with_input` is piped through the shell (`printf '%s' ... |
python3 -c ...`), so there are no temporary files and concurrent calls do not
collide.
They need `python3` / `node` on `PATH`.

**Rust static libraries.**
- Rust's allocator and Krait's use the same system allocator, but ownership
never crosses: Krait frees its own `CStr` arguments at scope end, and the Rust
side copies or borrows them.
A Rust panic unwinding out of an `extern "C"` function aborts the process
(standard Rust behaviour) - catch panics inside the Rust function if you need
to keep going.

## What is tested where

| Feature | Test |
|---|---|
| C ABI, CStr, Ptr, extern struct, callbacks, `krait bind` | `tests/pass/ffi.kr`, `tests/pass/cstr.kr`, `tests/native/sqlite3.kr`, `tests/native/sqlite_cb.kr`, `tests/native/cstruct.kr` |
| Rust staticlib | `tests/native/rustlib.kr` (built from `examples/rustlib`) |
| Package installation, restore, linking and native calls | `tests/pypi_packages.py`, `tests/npm_packages.py`, `tests/rust_packages.py` with local package fixtures |
| Python in-process | `tests/native/pyembed.kr` |
| Python child process | `tests/pass/interop_py.kr` |
| Node.js in-process | `tests/native/nodeembed.kr` (shim in `examples/nodelib`) |
| Node.js child process | `tests/pass/interop_node.kr` |

The `tests/pass/*` programs run through both backends and must print the same
output; `tests/native/*` programs are native-only and verified against recorded
output.
