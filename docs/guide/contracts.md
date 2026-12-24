# Contracts and proofs

Only when asked for: a program needs none.

```krait proved
fn clamp(x: i64, low: i64, high: i64) -> i64
    requires { low <= high }                    // what callers owe
    ensures { result >= low && result <= high }
{
    if x < low { low } else if x > high { high } else { x }
}

fn halvings(n: i64) -> i64
    requires { n >= 1 }
    ensures { result >= 0 }
{
    let mut left = n;
    let mut steps = 0;
    while left > 1
        invariant { steps >= 0 }
        invariant { steps <= n - left }         // what is known after the loop
        decreases { left }                      // why it ends
    {
        left = left / 2;
        steps += 1;
    }
    steps
}

// `where` is stricter: each call and the result have to be proved, or it does not compile.
fn at(n: i64 where { n > 0 }, i: i64 where { 0 <= i && i < n }) -> i64 where { result > 0 } {
    n - i
}

fn main() { println(clamp(12, 0, 9), halvings(40), at(5, 2)); }
```

What is not proved is checked in every run. Loop invariants and `where` have to be proved.

    krait contracts f.kr                     each contract, and if it is proved
    krait check f.kr --require-proved        fails when one is open
    krait check f.kr --require-contracts     fails when a function has no `ensures`
    krait check f.kr --no-traps              fails where a run-time error is possible
    krait check f.kr --allow-effects print   fails for files, processes, C (or `none`)
    krait audit f.kr                         lists such places and effects
    krait proofs f.kr                        the facts each proof rests on

- The prover knows ranges, linear facts (`low <= high`, `i < n`), the length of a `Buffer` or
  text in a variable (`i < buffer_len(b)`), and what the `ensures` of a call says without `||`.
  It does not know products of variables, or elements: a contract can bound a position or a
  count, not say "the largest element".
- `--no-traps` looks at all that a file uses, std too, and no `Vec` or `Map` passes: put
  functions over numbers, arrays, buffers and text in their own file.
- Only `while` takes an `invariant`. One can get lost after an `if`: end its block with `continue;`.
- Take a length as `let n = len(v);`, known to be 0 or more, unlike `v.len()`.
- `assert(c, "text")` is proved the same way, and helps later proofs.
- `forall i in 0..4 { n > i }` works in a contract, up to 256 values; there is no `exists`.
- Never weaken a contract to pass: say which one is open.
