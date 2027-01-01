# saanru compute

Applies a function to every `u32` of an array, on the CPU's cores or the Apple GPU.

```saanru map soften
fn soften(x: u32) -> u32 {
    let low: u32 = min(x & 255, 200);
    let high: u32 = (x >> 8) & 255;
    let step: u32 = if low > high { 3 } else if low == high { 2 } else { 1 };
    return if step >= 2 { (low + high) * step } else { high / 2 };
}

fn main() { println(soften(4660)); }
```

    saanru compute f.snru --map soften --eval 4660          one value, to check it
    saanru compute f.snru --map soften -o soften            a program: `u32`s in, `u32`s out
    saanru compute f.snru --map soften --emit-wasm -o soften.wasm  # exports saanru_scalar(u32)
    saanru compute f.snru --map soften --lib -o soften.dylib       a shared library
      --backend serial | cpu (default) | metal | auto | mixed
      --op sum | scan | zip       one `u64` total, `u64` running totals, or pairs for f(a, b)
      --map f,g                   g(f(x))

The program reads and writes binary numbers in the machine's order, without text:
`python3 -c 'import sys, array; array.array("I", [1, 2]).tofile(sys.stdout.buffer)' | ./soften`.
The library has one function for C, which gives 0 when it worked:
`int saanru_compute_run(const uint32_t *in, uint32_t n, void *out, size_t out_bytes, char *error, size_t error_size);`

A map is stricter than other Saanru:

- Every parameter, `let` and result is a `u32`, and every `let` says so.
- No operation may leave `u32` for any input: `x + 1` is refused, `(x & 255) + 1` and
  `min(x, 255) + 1` are not. A divisor needs `max(d, 1)`, a shift `n & 31`.
- Both arms of an `if` are always evaluated, so each has to be fine for every input.
  `if x > 0 { x - 1 } else { 0 }` is refused: write `max(x, 1) - 1`.
- A condition is one comparison. For `&&` nest two `if`s, for `||` use `else if`.
- No loops, `match`, assignments or other types. Write the steps out, or call a function
  for each. Functions and one closure over `u32` are fine.
- For a small table: `let mut b: Buffer<u32> = buffer_filled(4, 0);`, with literals as
  positions in `buffer_get(b, 1)` and `buffer_set(b, 1, x);`.

An error names the line, the ranges and what to write. `saanru run` accepts more, and gives
the same results for what both accept. For recursion see `saanru guide gpu`.
