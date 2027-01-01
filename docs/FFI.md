# Using existing libraries from Saanru

Saanru talks to C directly, without a C header parser as a dependency. Any library with a C ABI can be called by declaring the functions you
need with `extern fn`, describing the types that cross the boundary, and
linking the library. The compiler emits ordinary C calls, so the platform's
linker and normal library resolution apply.

## The short version

```saanru
// link: m  (or [link] libs = "m" in saanru.toml, or --link m)
extern fn atan2(y: f64, x: f64) -> f64;

fn main() {
    println(atan2(1.0, 1.0));
}
```

```sh
saanru build math.snru -o math --link m
./math
```

## Types that cross the boundary

| Saanru type | C type in the prototype |
|---|---|
| `i8` `i16` `i32` `i64` | `int8_t` `int16_t` `int32_t` `int64_t` |
| `u8` `u16` `u32` `u64` | `uint8_t` `uint16_t` `uint32_t` `uint64_t` |
| `f32` `f64` | `float` `double` |
| `bool` | `bool` |
| `CStr` | `const char*` (NUL-terminated, owned by Saanru) |
| `Ptr` | `void*` (opaque handle) |
| `&mut Ptr` | `void**` (out-parameter for a handle) |
| `&T` / `&mut T` where `T` is an `extern struct` | `const T*` / `T*` |
| `&T` / `&mut T` / a returned `T` where `T` is an [`extern type`](#handles) | `void*` / `void**` / `void*` |
| `fn(...) -> ...` | C function pointer (callback) |
| `&Port<i64>`, `&Port<f64>`, `&Port<String>` | `saanru_port *` of [`saanru_port.h`](INTEROP.md#messages-from-other-threads) |
| `extern struct` as return type | returned by value |

Saanru's integer values are 64-bit internally; the generated prototypes use the
declared width, so arguments are converted by C at the call.

## Declaring foreign functions

```saanru
// fragment
extern fn sqlite3_open(filename: CStr, db: &mut Ptr) -> i32;
extern fn sqlite3_close(db: Ptr) -> i32;
```

- `extern fn` declares a function with no body.
It is called by its declared name as
  the C symbol (so do not declare a Saanru wrapper with the same name).
- Contracts (`requires`/`ensures`) are not allowed on `extern fn`.
- Extern functions count as effects: a loop containing one is never
  parallelized, and a function calling one is never memoized.
- Only scalar types, `CStr`, `Ptr`, `&Ptr`/`&mut Ptr`, `&extern struct` /
  `&mut extern struct`, callbacks and `extern struct` returns are allowed.
Passing a normal Saanru struct, an array, a `String`, or a `Vec` to C is a
  compile error.

## Functions of the C library

`open`, `read`, `snprintf`, `qsort`, `poll`, `getenv` and some 300 others need no wrapper.
The compiler knows them (`src/libc.rs`) and calls them through the headers of the system:

```saanru
extern fn open(path: CStr, flags: i32, mode: i32) -> i32;
extern fn write(fd: i32, from: Ptr, n: i64) -> i64;
extern fn snprintf(to: Ptr, size: i64, format: CStr, n: i32) -> i32;

fn main() {
    let text: Buffer<u8> = buffer_filled(16, 0);
    println(snprintf(buffer_ptr(text), 16, cstr_from("%04d"), 42), ptr_read_str(buffer_ptr(text)));
}
```

- C converts numbers to its own types: `size_t` and `off_t` are an `i64`, `mode_t` is an
  `i32`. A declaration that would lose something is refused, and the message has the right
  one.
- `open`, `fcntl`, `ioctl` and the family of `printf` take more than they name. Declare the
  arguments that you pass.

Any other function is trusted to have the types you give it. If it takes a variable number
of arguments, as in `void note(int level, ...)`, put a C function of your own around it:
some systems pass those in another way, Apple Silicon among them, and nothing would notice.

## Linking libraries

`saanru.toml` says once what a program is linked with, for all commands:

```toml
[link]
libs = ["sqlite3"]                                  # -lsqlite3

[link.macos]
frameworks = ["AVFoundation", "AudioToolbox"]
sources = ["interop/playback.m"]
flags = ["-fobjc-arc"]

[link.linux]
libs = ["pulse"]
sources = ["interop/playback.c"]

[link.ios]
frameworks = ["AVFoundation"]
sources = ["interop/playback.m"]
flags = ["-fobjc-arc"]
```

| Key | What it is |
|---|---|
| `libs` | libraries, each as `-l<lib>`. `"sqlite3 m"` is a list too |
| `frameworks` | frameworks of macOS and iOS. On Linux those in `[link]` do nothing |
| `sources` | files of C (`.c`), C++ (`.cpp`, `.cc`), Objective-C (`.m`) and Objective-C++ (`.mm`) |
| `flags` | flags for these sources and for the linker. Each word is one string: `["-I", "include"]` or `["-Iinclude"]` |

What stands in `[link]` counts on every system, and `[link.macos]`, `[link.linux]` and `[link.ios]` come on top. The last one is for a phone and for its simulator. With `--target` it is
the system of the target. Any other key is an error, and so is a source file that is not there, also one for the other system.
WebAssembly and pages get nothing of `[link]`.

- **Sources** are compiled alone and kept in the cache. One is compiled again when it changes, or a header that it
  includes, its flags or the compiler. Its functions need C linkage: in C++ write `extern "C"`. The library of C++
  is linked when it is needed.
- **Flags** are not for the C that Saanru makes, because one such as `-ffast-math` would change what the program computes.
  For that there is `--cc-flags`. Paths start in the folder of the `saanru.toml`. Flags that say what is compiled and where it
  goes (`-c`, `-o`, `-x`, `-M`, `@file`) are refused.
- **Warnings** of a source are off, unless `flags` has one that begins with `-W`, such as `-Wall`. They come when the file is compiled,
  not in later runs.
- **A framework that nobody names**: when the link fails because a source imports it, the message says which one is missing.
- **Packages** bring their own `[link]`. It counts when the program loads the package ([PACKAGES.md](PACKAGES.md#c-in-a-package)).

For one command there are `--link sqlite3 --link m`, and `--cc-flags "-L/opt/lib -I/opt/include"`, which come after the flags of
packages. `--cc-flags` is for everything: the C of the program, the sources and the linker. It can name files as well, such as
`--cc-flags "shop.c"`. The `CC` environment variable names another C compiler; it takes no flags.

## Opaque handles: `Ptr`

Most C libraries hand back an opaque handle.
Use `Ptr` for it, `null_ptr()` to
create a null one, `ptr_is_null(p)` to test it, and `&mut Ptr` as an
out-parameter.

`tests/native/sqlite3.snru` (full file in the repository) opens an in-memory
database, creates a table, prepares a statement and reads a value:

```saanru
// link: sqlite3
extern fn sqlite3_open(filename: CStr, db: &mut Ptr) -> i32;
extern fn sqlite3_close(db: Ptr) -> i32;
extern fn sqlite3_exec(db: Ptr, sql: CStr, cb: Ptr, arg: Ptr, errmsg: &mut Ptr) -> i32;
extern fn sqlite3_prepare_v2(db: Ptr, sql: CStr, n: i32, stmt: &mut Ptr, tail: Ptr) -> i32;
extern fn sqlite3_step(stmt: Ptr) -> i32;
extern fn sqlite3_column_int(stmt: Ptr, col: i32) -> i32;
extern fn sqlite3_finalize(stmt: Ptr) -> i32;

fn main() {
    let mut db = null_ptr();
    println(sqlite3_open(cstr_from(":memory:"), &mut db));
    let mut err = null_ptr();
    println(sqlite3_exec(
        db,
        cstr_from("CREATE TABLE t(x INTEGER); INSERT INTO t VALUES (42);"),
        null_ptr(),
        null_ptr(),
        &mut err
    ));
    let mut stmt = null_ptr();
    println(sqlite3_prepare_v2(db, cstr_from("SELECT x FROM t;"), -1, &mut stmt, null_ptr()));
    println(sqlite3_step(stmt));
    println(sqlite3_column_int(stmt, 0));
    println(sqlite3_finalize(stmt));
    println(sqlite3_close(db));
}
```

`Ptr` values are native-only: the interpreter has no C pointers and stops with a
clear run-time error when it reaches such an extern call.

## Handles

A `Ptr` has to be freed by hand, and nothing stops a second `sqlite3_close`. An `extern type` is a
pointer that Saanru frees:

```saanru
mod std;
use std::result::Result;

extern type Database { drop: sqlite3_close }

extern fn sqlite3_open(filename: CStr, db: &mut Database) -> i32;
extern fn sqlite3_total_changes(db: &Database) -> i32;
extern fn sqlite3_exec(db: &Database, sql: CStr, cb: Ptr, arg: Ptr, err: Ptr) -> i32;

impl Database {
    fn open(path: str) -> Result<Database, String> {
        let mut db = null_ptr() as Database;
        if sqlite3_open(cstr_from(path), &mut db) != 0 { return Result::Err(format("cannot open {}", [str_from(path)])); }
        Result::Ok(db)
    }

    fn run(&self, sql: str) -> bool {
        sqlite3_exec(self, cstr_from(sql), null_ptr(), null_ptr(), null_ptr()) == 0
    }
}

fn main() -> Result<(), String> {
    let db = Database::open(":memory:")?;
    println(db.run("create table t(x); insert into t values (1), (2)"), sqlite3_total_changes(&db));
    Result::Ok(())
}                                          // sqlite3_close(db)
```

```sh
saanru run db.snru --link sqlite3             # true 2
```

- `drop` names the C function that frees one. It gets the pointer, and its result is ignored. It is
  called once, when the variable ends, is assigned again, or goes with what it is in. For NULL it is not
  called.
- C sees a pointer: `&Database` is `sqlite3 *`, `&mut Database` is `sqlite3 **` for functions that give
  one back, and a returned `Database` is one that Saanru frees from then on.
- It moves, as a `String` does, and can be in structs, enums and collections. Passing one by value to an
  `extern fn` is an error. `db as Ptr` is the pointer, which Saanru still frees, so
  a function that takes one over needs a `Ptr` all along.
- C libraries that count owners name that function too:
  `extern type Image { clone: image_retain, drop: image_release }`. Such a handle can be copied.
- It cannot be made with a literal, printed, compared, used as a key, or given to another thread.

## C strings: `CStr`

- `cstr_from(s: str) -> CStr` and `cstr_from_string(s: String) -> CStr` allocate a
  NUL-terminated copy.
- A `CStr` is refcounted and freed when the owning variable's scope ends.
A C
  library that keeps the pointer past the call (rare) would be using freed
  memory: libraries that copy the string, as sqlite3 does, are safe.
- Returning `CStr` from an extern function is rejected: the returned pointer is
  borrowed, not owned. Declare it as `-> Ptr`, and copy the text with
  `str_from(ptr_read_str(p))`. Test `ptr_is_null(p)` first if it can be NULL.

## Out-parameters and arrays: `buffer_ptr`

C writes a result through `int64_t *out` or fills an array: declare the parameter as
`Ptr`, and pass the memory of a `Buffer` with elements of that width.

```saanru
extern fn parse(text: CStr, value: Ptr, name: Ptr, size: i64) -> i32;

fn main() {
    let value: Buffer<i64> = buffer_filled(1, 0);    // int64_t *value
    let name: Buffer<u8> = buffer_filled(64, 0);     // char *name, int64_t size
    if parse(cstr_from("a=5"), buffer_ptr(value), buffer_ptr(name), buffer_len(name)) == 0 {
        println(buffer_get(value, 0), ptr_read_str(buffer_ptr(name)));
    }
}
```

`&mut Ptr` is for a handle that C gives back, and `&mut` of an `extern struct` for a struct
that it fills.

## C structs: `extern struct`

`extern struct` declares a struct with C layout and ABI field widths (plain C
field names, scalar fields only).
It can be passed by reference to `extern fn`, and returned by value.

```saanru
extern struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

extern fn clock_gettime(clk: i32, ts: &mut Timespec) -> i32;

fn main() {
    let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
    let rc = clock_gettime(0, &mut ts);
    println(rc);
    println(ts.tv_sec > 0);
    println(ts.tv_nsec >= 0);
}
```

## C calling back into Saanru

An `extern fn` parameter whose type is a function type (`fn(Ptr, i32, Ptr, Ptr) -> i32`)
becomes a C function pointer.
Pass a closure (or a Saanru function) and C can call it.
The closure's captured environment is kept alive for the call.

```saanru
// link: sqlite3
extern fn sqlite3_open(filename: CStr, db: &mut Ptr) -> i32;
extern fn sqlite3_close(db: Ptr) -> i32;
extern fn sqlite3_exec(db: Ptr, sql: CStr, cb: fn(Ptr, i32, Ptr, Ptr) -> i32, arg: Ptr, errmsg: &mut Ptr) -> i32;

fn main() {
    let mut db = null_ptr();
    println(sqlite3_open(cstr_from(":memory:"), &mut db));

    let rows = |_user: Ptr, ncols: i32, values: Ptr, _names: Ptr| -> i32 {
        let mut i = 0;
        while i < ncols {
            let cell = ptr_read_ptr(ptr_offset(values, i * 8));
            println(format("col {} = {}", [int_to_str(i), str_from(ptr_read_str(cell))]));
            i = i + 1;
        }
        return 0;
    };

    let mut err = null_ptr();
    let sql = cstr_from("CREATE TABLE t(x INTEGER, y TEXT); INSERT INTO t VALUES (42, 'hello'); SELECT x, y FROM t;");
    println(sqlite3_exec(db, sql, rows, null_ptr(), &mut err));
    println(sqlite3_close(db));
}
```

Limitations of callbacks: the closure is stored in a static slot before the call,
so a callback must not be invoked asynchronously after the extern call returns,
and recursive/re-entrant callbacks of the same call site are not supported.
C can call it only on the thread that gave it to C, also one that the program started with `spawn`. On
another thread the closure does not run, and the program stops with `E_RUNTIME_UNSUPPORTED`. From there it can send
to a [`Port`](INTEROP.md#messages-from-other-threads).
Callback arguments are raw pointers; use `ptr_read_i64`, `ptr_read_ptr`,
`ptr_read_str` and `ptr_offset` to read them.

## Reading pointer data

| Builtin | Meaning |
|---|---|
| `ptr_offset(p: Ptr, bytes: i64) -> Ptr` | `(char*)p + bytes` |
| `ptr_read_i64(p: Ptr) -> i64` | read an `int64_t` at `p` |
| `ptr_read_ptr(p: Ptr) -> Ptr` | read a pointer-sized word at `p` |
| `ptr_read_str(p: Ptr) -> str` | view a NUL-terminated C string (no copy) |

These are unsafe: they trust the pointer and the type.
They work in native builds
only.

## Generating declarations from a header: `saanru bind`

`saanru bind` writes the declarations for the functions of a C header, given as a file or
by the name that a C program includes it with:

```sh
saanru bind sqlite3.h --out sqlite3.snru
saanru bind tests/bind/sample.h
```

```saanru
// fragment
// Written by `saanru bind` from tests/bind/sample.h.
// For NULL, or for an array where a reference to one struct is taken, write `Ptr` instead.
extern struct SamplePoint { lat: f64, lon: f64 } // sample_point

extern fn sample_hash(text: CStr, len: u64) -> u64;
extern fn sample_length(from: &SamplePoint, to: &SamplePoint) -> f64;
extern fn sample_open(path: CStr, mode: i32) -> Ptr;
extern fn sample_open_into(path: CStr, ctx: &mut Ptr) -> i32;
extern fn sample_walk(ctx: Ptr, visit: fn(Ptr, i32) -> i32, data: Ptr) -> i32;

// Left out:
// sample_log: it takes `...`; put a C function of your own around it
```

Use the file as a module: `mod sqlite3;`, then `sqlite3::sqlite3_open(...)`.

- The C compiler reads the header first, so macros and `#if` have done their work, and
  types of other headers are known. `--cc-flags "-I/opt/include"` goes to it. Without a C
  compiler the header is read as it is, and what macros hide is missing.
- Bound is what the header declares, itself or in parts of it such as `_string.h`,
  `bits/mathcalls.h` or, for `curl/curl.h`, the others in that folder. What else it
  includes is not. `--only name1,name2` binds just those.
- A pointer to a struct is a reference if all fields are numbers or pointers, and a `Ptr`
  otherwise. A callback is a function type, `T **` is a `&mut Ptr`, `const char *` a `CStr`.
- No header says whether a pointer may be NULL, points to one value or to many, and who
  frees it. Read its documentation, and change a declaration to `Ptr` where you need that.
- A function that takes `...`, a struct by value, a `long double` or a `va_list` is left
  out, with the reason at the end of the file.

## Running externs in the interpreter

The interpreter implements a subset of libc math (`atan2`, `hypot`, `cbrt`,
`exp`, `log`, `log10`, `ceil`, `round`, `trunc`, `fmod`, `copysign`, `fmin`,
`fmax`, `atoi`) so FFI programs stay testable without a C toolchain.
Any other extern function is a clear run-time error in the interpreter
(`extern function ... is not available in the interpreter`) and works only in
native builds.

## Using libraries of other languages

Python and JavaScript need no C interface: `use python::numpy as np;`, `use npm::lodash;` and
`extern python fn` are in [INTEROP.md](INTEROP.md#python-and-javascript), and so is
`extern rust fn`, which makes the wrapper for a Rust function. What follows is for libraries that
were built on their own.

### Rust (or C++, Zig, Swift, Go) libraries through the C ABI - native

Any Rust crate can be used if you expose the functions you need with the C
ABI (`#[no_mangle] pub extern "C" fn`). The same applies to C++ with
`extern "C"`, Zig `export`, Swift `@_cdecl` or Go `//export`.

1. In the Rust crate, set `crate-type = ["staticlib"]` in `Cargo.toml` and
   export functions:

   ```rust
   use std::ffi::CStr;
   use std::os::raw::c_char;

   #[no_mangle]
   pub extern "C" fn saanru_rust_add(a: i64, b: i64) -> i64 {
       a + b
   }

   #[no_mangle]
   pub extern "C" fn saanru_rust_len(s: *const c_char) -> i64 {
       if s.is_null() { return -1; }
       unsafe { CStr::from_ptr(s) }.to_bytes().len() as i64
   }
   ```

2. Build it: `cargo build --release` produces
   `target/release/libsaanru_rustlib.a`.

3. Declare the functions in Saanru and call them:

   ```saanru
   extern fn saanru_rust_add(a: i64, b: i64) -> i64;
   extern fn saanru_rust_len(s: CStr) -> i64;

   fn main() {
       println(saanru_rust_add(2, 40));
       println(saanru_rust_len(cstr_from("hello")));
   }
   ```

4. Link the static library and pass its directory:

   ```sh
   saanru build app.snru -o app \
       --link saanru_rustlib \
       --cc-flags "-Lexamples/rustlib/target/release"
   ./app
   ```

The repository has a complete working example: `examples/rustlib` (the Rust
crate) and `examples/native/interop_rust.snru` (the Saanru program), tested as
`tests/native/rustlib.snru`.

## Full working examples in the repository

| File | Shows |
|---|---|
| `tests/pass/ffi.snru` | libm math through `extern fn` (both backends) |
| `tests/pass/cstr.snru` | `CStr`, `null_ptr`, `ptr_is_null`, `atoi` (both backends) |
| `tests/native/sqlite3.snru` | handles, `&mut Ptr` out-params, `CStr` (native) |
| `tests/native/sqlite_cb.snru` | C calling back into a Saanru closure (native) |
| `tests/native/cstruct.snru` | `extern struct` with `clock_gettime` (native) |
| `tests/bind/sample.h` | input for `saanru bind` |

## What is not supported yet

- Passing Saanru structs, arrays, `String`, `Vec` or `Buffer` by value to C.
- `extern struct` fields other than scalars, or pointers to arbitrary C structs (use
  `Ptr` and `ptr_read_*`).
- Returning `CStr` from an extern function.
- Calling extern functions from the interpreter beyond the libc math subset.
