# Calling C

Declare the functions, and link the library or its source. `krait bind shop.h --out shop.kr`
does it for a whole header, also `sqlite3.h`; then `mod shop;`.

```krait
extern fn shop_open(name: CStr, out: &mut Ptr) -> i32;        // struct shop **out
extern fn shop_find(s: Ptr, what: CStr, out: &mut Item) -> i32;    // item *out
extern fn shop_total(s: Ptr, sum: Ptr) -> i32;                // int64_t *sum
extern fn shop_names(s: Ptr, text: Ptr, size: i64) -> i32;    // char *text
extern fn shop_error() -> Ptr;                                // const char *
extern fn shop_close(s: Ptr);

extern struct Item { price: f64, count: i32 }                 // the fields of the C struct

fn main() {
    let mut shop = null_ptr();
    if shop_open(cstr_from("corner"), &mut shop) != 0 {
        println("error:", ptr_read_str(shop_error()));
        return;
    }
    let mut item = Item { price: 0.0, count: 0 };
    println(shop_find(shop, cstr_from("tea"), &mut item), item.price, item.count);

    let sum: Buffer<i64> = buffer_filled(1, 0);
    shop_total(shop, buffer_ptr(sum));
    println(buffer_get(sum, 0));

    let text: Buffer<u8> = buffer_filled(256, 0);
    shop_names(shop, buffer_ptr(text), buffer_len(text));
    println(ptr_read_str(buffer_ptr(text)));
    shop_close(shop);
}
```

    krait run f.kr --cc-flags "shop.c"  or --link shop --cc-flags "-L/opt/lib"

In a project `[link]` in `krait.toml` has it: `sources = ["interop/shop.c"]`,
`libs`, `flags`; in `[link.macos]` also `frameworks`.

| C | Krait |
|---|---|
| `int`, `int64_t`, `size_t`, `double`, `bool` | `i32`, `i64`, `u64`, `f64`, `bool` |
| `const char *` parameter | `CStr`, from `cstr_from(text)` |
| `T *` only passed on | `Ptr`; `null_ptr()`, `ptr_is_null(p)` |
| `T **out` | `&mut Ptr` of a `let mut p = null_ptr();` |
| `struct *` with fields | `&S` or `&mut S` of an `extern struct` |
| `int *out`, arrays | `Ptr`: `buffer_ptr(b)` of a `Buffer<i32>` |
| returned `char *` | `Ptr`; `str_from(ptr_read_str(p))` copies it |
| `int (*f)(void *)` | `fn(Ptr) -> i32`; pass a closure |

- C must not touch closures and `CStr`s after the call. Nothing frees what C allocated.
- Other threads of C send to a `&std::task::Port<i64>`: `krait_port.h`.
- To read memory: `ptr_offset(p, bytes)`, `ptr_read_i64`, `ptr_read_ptr`.
- Functions of the C library (`open`) are known: a wrong declaration is refused, with
  the right one. Others are trusted; wrap one with `...` in C.
- `--interp` can do none of this.
