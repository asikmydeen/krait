# Contracts

`requires` is what callers owe, `ensures` what the function gives, with `result`
for its value, and `invariant` what holds at the start of every round of a loop.
Each is proved while compiling or checked while running. One that is false is a
compile error where that can be seen, and else a run-time error.

`saanru contracts f.snru --json` says which are proved.

## What the prover does

It follows ranges of integers, linear facts such as `lo <= hi`, and the length of an array,
or of a `Buffer` or text in a variable. It does not know what is in a `Vec`, or that an
index into one is below its length, and learns about most calls only what the callee's
`ensures` says. Pure functions over enums and structs are followed into their definition,
see "What a tree contains". If `z3` is installed it is asked about the rest.

`saanru proofs f.snru` shows what each proof rests on, down to index and overflow checks
that are left out. If something you expect to be proved is `[unproved]`, look at which
facts the proofs near it use, and add the missing one as a `requires` or `invariant`.

Proved:

```saanru proved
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

```saanru proved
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

What a tree contains: write it as a function that takes the enum apart with `match`,
without loops or assignments, and use it in clauses. The `ensures` of the recursive
call is what the induction rests on:

```saanru proved
enum List { End, Item(i64, List) }

fn length(l: &List) -> i64
    ensures { result >= 0 }
{
    match l {
        List::End => 0,
        List::Item(x, rest) => 1 + length(&rest),
    }
}

fn join(a: List, b: List) -> List
    ensures { length(&result) == length(&a) + length(&b) }
{
    match a {
        List::End => b,
        List::Item(x, rest) => List::Item(x, join(rest, b)),
    }
}

fn main() {
    println(length(&join(List::Item(1, List::End), List::Item(2, List::End))));
}
```

If a proof needs a fact that takes an induction of its own, make that fact the
`ensures` of a small recursive function, and call it where the fact is needed. A
clause is still evaluated in every run, so one that goes through a whole tree costs
time in each call: `saanru build --no-check` leaves clauses out, but overflow checks and
the bounds checks of arrays too.

Not proved, but still checked in every run: products of variables, the contents
of a `Vec`, and sums over a loop.

```saanru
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

`saanru check f.snru --no-traps` names each place left. Usually one of these removes it:

- Arithmetic that may overflow: bound the inputs with `requires`.
- An index into an array, a `Buffer` or a text: compare it with the length, or loop with
  `for i in 0..len(a)`. One into a `Vec` always stays checked, so a program that uses one
  does not pass.
- A division: `requires { b > 0 }`, or test for zero first.
- A call: the caller has to establish the callee's `requires`.

```saanru proved
struct Bytes { data: Buffer<u8>, len: i64 }

fn sum(b: &Buffer<u8>, from: i64, to: i64) -> i64
    requires { 0 <= from && from <= to && to <= buffer_len(b) }
{
    let mut total = 0;
    for i in from..to { total += buffer_get(b, i) as i64; }
    total
}

fn sum_all(s: &Bytes) -> i64 {
    let b = s.data;    // nothing is known about the length of a field, so name it first
    sum(&b, 0, buffer_len(b))
}

/// Where the first `:` is, or -1.
fn colon(line: str) -> i64
    ensures { result >= -1 && result < str_len(line) }
{
    let mut i = 0;
    while i < str_len(line) {
        if str_byte(line, i) == 58 { return i; }
        i += 1;
    }
    -1
}

fn main() {
    println(sum_all(&Bytes { data: buffer_filled(4, 9), len: 4 }), colon("Host: x"));
}
```

`test_*` functions count too: put them in a file of their own. Running out of memory or
stack is not covered.

## Is the contract worth anything?

Break the body on purpose and check again. If nothing complains, the contract does
not say what you meant. An `ensures` that repeats the body only checks typing.
