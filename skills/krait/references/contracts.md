# Contracts

`requires` is what callers owe, `ensures` what the function gives, with `result`
for its value, and `invariant` what holds at the start of every round of a loop.
Each is proved while compiling or checked while running. One that is false is a
compile error where that can be seen, and else a run-time error.

`krait contracts f.kr --json` says which are proved.

## What the prover does

It follows ranges of integers and linear facts such as `lo <= hi`. It does not
know what is in a `Vec`, does no induction, and learns about a call only what the
callee's `ensures` says. If `z3` is installed it is asked about the rest.

`krait proofs f.kr` shows what each proof rests on, down to index and overflow checks
that are left out. If something you expect to be proved is `[unproved]`, look at which
facts the proofs near it use, and add the missing one as a `requires` or `invariant`.

Proved:

```krait proved
fn clamp(x: i64, lo: i64, hi: i64) -> i64
    requires { lo <= hi }
    ensures { result >= lo }
    ensures { result <= hi }
{
    if x < lo {
        return lo;
    }
    if x > hi {
        return hi;
    }
    x
}

fn main() {
    println(clamp(12, 0, 9));
}
```

A loop needs an invariant for what is to be known after it:

```krait proved
fn count_up(n: i64) -> i64
    requires { n >= 0 }
    requires { n <= 1000 }
    ensures { result == n }
{
    let mut i = 0;
    while i < n
        invariant { i >= 0 }
        invariant { i <= n }
    {
        i += 1;
    }
    i
}

fn main() {
    println(count_up(3));
}
```

Not proved, but still checked in every run: products of variables, the contents
of a `Vec`, and sums over a loop.

```krait
fn square(x: i64) -> i64
    requires { x >= -1000 && x <= 1000 }
    ensures { result == x * x }
{
    x * x
}

fn main() {
    println(square(5));
}
```

## No run-time errors

`krait check f.kr --no-traps` names each place left. Usually one of these removes it:

- Arithmetic that may overflow: bound the inputs with `requires`.
- An index: loop with `for i in 0..len(v)` and don't change `v` in the loop, or use
  `v.try_get(i)`, which returns a `Maybe`.
- A division: `requires { b > 0 }`, or test for zero first.
- A call: the caller has to establish the callee's `requires`.

Running out of memory or stack is not covered.

## Is the contract worth anything?

Break the body on purpose and check again. If nothing complains, the contract does
not say what you meant. An `ensures` that repeats the body only checks typing.
