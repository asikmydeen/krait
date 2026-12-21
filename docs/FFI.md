# Using existing libraries from Krait

Krait has no package registry and no C header parser dependency: it talks to C
directly. Any library with a C ABI can be called by declaring the functions you
need with `extern fn`, describing the types that cross the boundary, and
linking the library. The compiler emits ordinary C calls, so the platform's
linker and normal library resolution apply.

## The short version

```krait
// link: m  (or [link] libs = "m" in krait.toml, or --link m)
extern fn atan2(y: f64, x: f64) -> f64;

fn main() {
    println(atan2(1.0, 1.0));
}
```

```sh
krait build math.kr -o math --link m
./math
```

## Types that cross the boundary

| Krait type | C type in the prototype |
|---|---|
| `i8` `i16` `i32` `i64` | `int8_t` `int16_t` `int32_t` `int64_t` |
| `u8` `u16` `u32` `u64` | `uint8_t` `uint16_t` `uint32_t` `uint64_t` |
| `f32` `f64` | `float` `double` |
| `bool` | `bool` |
| `CStr` | `const char*` (NUL-terminated, owned by Krait) |
| `Ptr` | `void*` (opaque handle) |
| `&mut Ptr` | `void**` (out-parameter for a handle) |
| `&T` / `&mut T` where `T` is an `extern struct` | `const T*` / `T*` |
| `fn(...) -> ...` | C function pointer (callback) |
| `extern struct` as return type | returned by value |

Krait's integer values are 64-bit internally; the generated prototypes use the
declared width, so arguments are converted by C at the call.

## Declaring foreign functions

```krait
// fragment
extern fn sqlite3_open(filename: CStr, db: &mut Ptr) -> i32;
extern fn sqlite3_close(db: Ptr) -> i32;
```

- `extern fn` declares a function with no body.
It is called by its declared name as
  the C symbol (so do not declare a Krait wrapper with the same name).
- Contracts (`requires`/`ensures`) are not allowed on `extern fn`.
- Extern functions count as effects: a loop containing one is never
  parallelized, and a function calling one is never memoized.
- Only scalar types, `CStr`, `Ptr`, `&Ptr`/`&mut Ptr`, `&extern struct` /
  `&mut extern struct`, callbacks and `extern struct` returns are allowed.
Passing a normal Krait struct, an array, a `String`, or a `Vec` to C is a
  compile error.

## Linking libraries

Three equivalent ways to add `-l<lib>`:

1. `krait build file.kr --link sqlite3 --link m` (repeatable),
2. `[link] libs = "sqlite3 m"` in the nearest `krait.toml`,
3. `[dependencies]` path packages whose own code uses externs.

Extra compiler flags go through `--cc-flags "-L/opt/lib -I/opt/include"` and
the `CC` environment variable (`CC="cc -arch x86_64"`).

## Opaque handles: `Ptr`

Most C libraries hand back an opaque handle.
Use `Ptr` for it, `null_ptr()` to
create a null one, `ptr_is_null(p)` to test it, and `&mut Ptr` as an
out-parameter.

`tests/native/sqlite3.kr` (full file in the repository) opens an in-memory
database, creates a table, prepares a statement and reads a value:

```krait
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

## C strings: `CStr`

- `cstr_from(s: str) -> CStr` and `cstr_from_string(s: String) -> CStr` allocate a
  NUL-terminated copy.
- A `CStr` is refcounted and freed when the owning variable's scope ends.
A C
  library that keeps the pointer past the call (rare) would be using freed
  memory: libraries that copy the string, as sqlite3 does, are safe.
- Returning `CStr` from an extern function is rejected: the returned pointer is
  borrowed, not owned.

## C structs: `extern struct`

`extern struct` declares a struct with C layout and ABI field widths (plain C
field names, scalar fields only).
It can be passed by reference to `extern fn`, and returned by value.

```krait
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

## C calling back into Krait

An `extern fn` parameter whose type is a function type (`fn(Ptr, i32, Ptr, Ptr) -> i32`)
becomes a C function pointer.
Pass a closure (or a Krait function) and C can call it.
The closure's captured environment is kept alive for the call.

```krait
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

## Generating declarations from a header: `krait bind`

`krait bind` scans a C header and emits `extern fn` declarations for every
function whose parameter and return types map exactly to Krait FFI types:

```sh
krait bind tests/bind/sample.h --out bindings.kr
```

```krait
// fragment
// Bindings generated by `krait bind` from tests/bind/sample.h.
// Only functions whose C types map exactly to Krait FFI types are listed.
extern fn sample_add(a: i32, b: i32) -> i32;
extern fn sample_scale(x: f64, factor: f32) -> f64;
extern fn sample_hash(text: CStr, len: u64) -> u64;
extern fn sample_reset();
extern fn sample_now(flags: u32) -> i64;
```

Functions using structs, arrays, function pointers, varargs or unknown types are
skipped and counted, so the output always type-checks.
Use `--only name1,name2` to
restrict it to the functions you want.

The generated file is a starting point: you still have to review the
declarations, and types that are not in the table above need manual
`extern struct` / `Ptr` work.

## Running externs in the interpreter

The interpreter implements a subset of libc math (`atan2`, `hypot`, `cbrt`,
`exp`, `log`, `log10`, `ceil`, `round`, `trunc`, `fmod`, `copysign`, `fmin`,
`fmax`, `atoi`) so FFI programs stay testable without a C toolchain.
Any other extern function is a clear run-time error in the interpreter
(`extern function ... is not available in the interpreter`) and works only in
native builds.

## Full working examples in the repository

| File | Shows |
|---|---|
| `tests/pass/ffi.kr` | libm math through `extern fn` (both backends) |
| `tests/pass/cstr.kr` | `CStr`, `null_ptr`, `ptr_is_null`, `atoi` (both backends) |
| `tests/native/sqlite3.kr` | handles, `&mut Ptr` out-params, `CStr` (native) |
| `tests/native/sqlite_cb.kr` | C calling back into a Krait closure (native) |
| `tests/native/cstruct.kr` | `extern struct` with `clock_gettime` (native) |
| `tests/bind/sample.h` | input for `krait bind` |

## What is not supported yet

- Passing Krait structs, arrays, `String`, `Vec` or `Buffer` by value to C.
- `extern struct` fields other than scalars, or pointers to arbitrary C structs (use
  `Ptr` and `ptr_read_*`).
- Returning `CStr` from an extern function.
- Generating bindings for struct/pointer-heavy headers automatically.
- Calling extern functions from the interpreter beyond the libc math subset.
