# Project laws

Keep the claims in `LAWS.snru` and import the implementation as an ordinary Saanru module.
Run from the repository root after building the CLI.

```sh
target/debug/saanru laws examples/laws/LAWS.snru --require floor_zero,keep_positive --json
python3 tests/laws/check.py
```

The example checks that clamping always gives a nonnegative value and preserves
positive inputs. Each law is a root function with a postcondition.

```saanru
mod numbers;

fn keep_positive(x: i64) -> i64
    requires { x > 0 }
    ensures { result == x }
{
    return numbers::clamp(x);
}
```

The body must return one resolved, imported Saanru function call with all
parameters forwarded unchanged in order. An imported function with the same
short name cannot satisfy a required root law. The implementation supplies its
own checked contracts so the prover can reason across the module boundary.
A wrong implementation fails even when the wrapper follows from its declared
contract. Optional `PROOFS.snru` helpers can be included with `mod PROOFS;` and
used as ordinary checked functions. There is no implicit proof script or trusted
helper. Only imported modules participate.

## Universal laws and checked instances

A law's parameters are implicitly universally quantified. For every i64
`x > 0`, the checked `keep_positive` wrapper above returns `x`. To reuse that
fact twice, add this root function to the same file.

```saanru
fn twice(y: i64) -> i64
    requires { y > 0 }
    ensures { result == y }
{
    return keep_positive(keep_positive(y));
}
```

```sh
target/debug/saanru laws LAWS.snru --require keep_positive --instantiate twice=keep_positive --json
```

The inner call uses the premise on `y`. Its postcondition establishes that
the outer argument equals `y`, so the outer call also satisfies its premise.
Changing the derived premise to `y >= 0` fails at the call boundary. The
ordinary prover substitutes actual arguments at each call. The same replay,
termination, policy and non-vacuity checks apply to both functions.

Repeat `--instantiate DERIVED=BASE` for distinct derived names. Each base
must appear in `--require` and still forward all parameters to the imported
implementation. A derived name cannot also be required or serve as a base.
JSON lists instances after required laws, with the base name as their
`target`. Protect the entire invocation and both declarations in CI.

This form supports bases with one or more i64 parameters and derived
functions with zero or more i64 parameters. Both return i64. The derived
body must be a single return of the named base applied to integer literals,
parameters, negation, addition, subtraction, multiplication or nested calls
to that same base. Arguments may repeat or change order. Arithmetic must
pass the existing safety checks. A zero-parameter instance proves a specific
case. This adds no quantifier syntax inside expressions, automatic instance
search or trusted axioms.

## Acceptance

The file defaults to `LAWS.snru`. Supply at least one exact name with `--require`.
Repeat the flag or use commas. Exit codes are 0 for acceptance, 1 for rejection
and 2 for invalid arguments. All checks are read-only.

- Keep the required names and invocation in trusted CI. Protect the law file,
  proof helpers and any saved evidence from routine implementation edits.
  Review changes to premises, targets and claims separately. The CLI cannot
  detect an intentionally weakened specification from a name alone.
- Required laws have an i64 result and parameters that are i64 or plain data:
  structs, tuples and enums of integers and booleans, also by `&`. Clauses can
  speak of the i64 ones. For each postcondition,
  the checker must find inputs satisfying every premise and a hypothetical
  result violating that clause. It tries 0, ±1, ±2, 10, 100 and both i64
  endpoints, with input tuples constant or stepping by ±1. The witness evaluator
  supports comparisons, boolean connectives and checked integer negation,
  addition, subtraction and multiplication. Unsupported or unsampled cases
  can reject valid laws. Witnesses establish non-vacuity only.
- The compiler checks the entire loaded program, including helpers. All proof
  obligations must have replayable evidence. Premises are assumptions on entry
  and calls must discharge them. The policy audit rejects traps and effects.
- Everything must be shown to end, even unused functions. A function that can
  get back to itself needs a [`decreases`](SPEC.md) clause, and so does every
  function on the way. A loop needs one unless it counts: `for i in a..b`, or a
  `while` that compares an i64 declared in the same block with a literal or an
  immutable variable and steps it by one, in every pass, towards that bound. The
  assertions made of the clauses must be proved like all others. A contract may
  not take part in the recursion.
- Recursion on data needs no `decreases` when one value gets smaller in every
  call. For a function that calls itself, each call passes, for one and the same
  parameter, something that a `match` took out of the argument. Functions that
  call each other each have such a parameter, and may also pass it on whole, as
  long as calls that do so never lead back to where they began. Values are
  finite: an enum cannot contain itself, and what a `match` binds is a copy that
  nobody else changes. Data with a `Vec` in it is not recognized.
- Recursion that ends can still need more stack than there is. That is not among
  the claims, and `saanru audit` goes on listing it.
- Use scalar i64 or bool helpers, direct calls, `abs`, `min`, `max`, `assert`,
  branches, `match` and assignments to variables. Indirect calls, externs,
  strings and storage are excluded.

[examples/laws/recursive](../examples/laws/recursive/lib.snru) has Ackermann's function, a proof by
induction (`count(n) == n`, from its `ensures` at `n - 1`), a `for` and a
halving loop:

```sh
target/release/saanru laws examples/laws/recursive/LAWS.snru --require counts,ack_nonneg,up,half
```

[examples/laws/trees](../examples/laws/trees/lib.snru) has claims about every tree, proved by
induction on it:

```sh
target/release/saanru laws examples/laws/trees/LAWS.snru --require height_bounded,largest_within
```

- `--json` emits one object. Check `ok` for acceptance. `laws` includes each
  requested name and resolved target after successful analysis. Missing or
  malformed laws are marked `missing` or `invalid`. Valid wrappers are marked
  `rejected` if any project check fails. `obligations` distinguishes assumed,
  runtime-checked, unproved and proved contracts with source locations.
  `errors` includes policy and replay failures. `tested` is empty because this
  command never runs tests. Run `saanru test` separately.

## Replay saved evidence

By default the checker collects and replays fresh evidence. To require an
existing record, save it once from reviewed sources and verify it in CI.

```sh
target/debug/saanru proofs examples/laws/LAWS.snru --lib -o evidence.json
target/debug/saanru laws examples/laws/LAWS.snru --require floor_zero --require keep_positive --verify evidence.json
```

Use the same source paths for both commands. The saved JSON must match the
current proof record, including locations, and replay successfully. A proof
record covers proof obligations. Source changes that preserve the record
still need review.
