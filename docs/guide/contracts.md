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

- The prover knows ranges and linear facts (`low <= high`, `i < n`), and what an `ensures` says
  about a call. It does not know products of variables, what is in a `Vec`, or that an index
  into a `Vec` or `Buffer` is below its length.
- So `--no-traps` fits functions over numbers and arrays: bound inputs with `requires`, loop
  with `for i in 0..len(a)`, test a divisor for zero. It includes `test_*` functions: put them
  in another file.
- Take a length as `let n = len(v);`, which is known to be 0 or more, unlike `v.len()`.
- An invariant can get lost where `if` and `else` meet: end the first with `continue;`.
- `assert(c, "text")` is proved the same way, and helps later proofs.
- `forall i in 0..4 { n > i }` works in a contract, for up to 256 values.
- Do not weaken a contract to pass: say which one is open. One that means something fails when
  you break the body.
