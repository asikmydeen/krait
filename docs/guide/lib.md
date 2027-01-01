# A library for C and Python

    saanru build stats.snru --lib --strict-exports

writes `stats.dylib` (Linux: `libstats.so`), `stats.h` and `stats.py`. `main` is not needed;
without it, check with `saanru check stats.snru --lib`.

```saanru
mod std;
use std::vec::Vec;

/// Counts the bytes equal to `wanted`.
fn count(data: &Buffer<u8>, wanted: u8) -> i64 {
    let mut n = 0;
    for i in 0..buffer_len(data) {
        if buffer_get(data, i) == wanted { n += 1; }
    }
    n
}

/// Multiplies each number, in the caller's memory.
fn scale(xs: &mut Buffer<f64>, by: f64) {
    for i in 0..buffer_len(xs) { buffer_set(xs, i, buffer_get(xs, i) * by); }
}

fn squares(n: i64) -> Vec<i64> {
    let mut out = Vec::new();
    for i in 0..n { out.push(i * i); }
    out
}

fn main() {}
```

```python
import stats
stats.count(b"a,b,c", 44)         # 2
stats.scale(xs, 2.0)              # an array.array("d"), or NumPy
list(stats.squares(3))            # [0, 1, 4]
```

```c
#include "stats.h"      /* cc use.c stats.dylib -o use; Linux: cc use.c "$PWD/libstats.so" -o use */
int64_t n = stats_count(text, 5, ',');     /* a pointer and a count */
stats_scale(xs, 2, 2.0);
int64_t *q = stats_squares(3, &n);         /* n = 3 */
stats_free(q);
```

Every function of the file that is not generic is exported, if its types can cross.
`--strict-exports` makes it an error when they cannot: move helpers to a module.

| Saanru | C | Python |
|---|---|---|
| numbers, `bool` | the same | `int`, `float`, `bool` |
| `str`, `String` | `const char *`; a result is freed with `stats_free` | `str` |
| `&Buffer<T>` | `const T *b, int64_t b_len` | bytes, array, NumPy |
| `&mut Buffer<T>` | `T *b, int64_t b_len` | the same, writable |
| returned `Buffer<T>`, `Vec<T>` | `T *` with `int64_t *result_len`, to free | `bytes` for `u8`, else `array` |

- `T` is a number. No `Vec` parameters, structs or enums. Text ends at the first NUL.
- To refuse an argument: `assert(size > 0, "size must be positive");`. Such an error, like any
  run-time error, does not end the host. In C the call returns 0 and `stats_error()` gives the
  message, NULL after a call that worked. Python raises `stats.SaanruError`.
- `buffer_filled(n: i64, x: T) -> Buffer<T>`, `buffer_len(b) -> i64`, `buffer_get(b, i: i64) -> T`,
  `buffer_set(b, i: i64, x: T)`.
- C has to give the right count, and buffers that are written must not overlap others.
- The C program finds the library where it was built. To move them: `docs/INTEROP.md`.
