# Project laws

Keep the claims in `LAWS.kr` and import the implementation as an ordinary Krait module.
Run from the repository root after building the CLI.

```sh
target/debug/krait laws examples/laws/LAWS.kr --require floor_zero,keep_positive --json
python3 tests/laws/check.py
```

The example checks that clamping always gives a nonnegative value and preserves
positive inputs. Each law is a root function with a postcondition.

```krait
mod numbers;

fn keep_positive(x: i64) -> i64
    requires { x > 0 }
    ensures { result == x }
{
    return numbers::clamp(x);
}
```

The body must return one resolved, imported Krait function call with all
parameters forwarded unchanged in order. An imported function with the same
short name cannot satisfy a required root law. The implementation supplies its
own checked contracts so the prover can reason across the module boundary.
A wrong implementation fails even when the wrapper follows from its declared
contract. Optional `PROOFS.kr` helpers can be included with `mod PROOFS;` and
used as ordinary checked functions. There is no implicit proof script or trusted
helper. Only imported modules participate.

## Acceptance

The file defaults to `LAWS.kr`. Supply at least one exact name with `--require`.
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
  the claims, and `krait audit` goes on listing it.
- Use scalar i64 or bool helpers, direct calls, `abs`, `min`, `max`, `assert`,
  branches, `match` and assignments to variables. Indirect calls, externs,
  strings and storage are excluded.

[examples/laws/recursive](../examples/laws/recursive/lib.kr) has Ackermann's function, a proof by
induction (`count(n) == n`, from its `ensures` at `n - 1`), a `for` and a
halving loop:

```sh
target/release/krait laws examples/laws/recursive/LAWS.kr --require counts,ack_nonneg,up,half
```

[examples/laws/trees](../examples/laws/trees/lib.kr) has claims about every tree, proved by
induction on it:

```sh
target/release/krait laws examples/laws/trees/LAWS.kr --require height_bounded,largest_within
```

- `--json` emits one object. Check `ok` for acceptance. `laws` includes each
  requested name and resolved target after successful analysis. Missing or
  malformed laws are marked `missing` or `invalid`. Valid wrappers are marked
  `rejected` if any project check fails. `obligations` distinguishes assumed,
  runtime-checked, unproved and proved contracts with source locations.
  `errors` includes policy and replay failures. `tested` is empty because this
  command never runs tests. Run `krait test` separately.

## Replay saved evidence

By default the checker collects and replays fresh evidence. To require an
existing record, save it once from reviewed sources and verify it in CI.

```sh
target/debug/krait proofs examples/laws/LAWS.kr --lib -o evidence.json
target/debug/krait laws examples/laws/LAWS.kr --require floor_zero --require keep_positive --verify evidence.json
```

Use the same source paths for both commands. The saved JSON must match the
current proof record, including locations, and replay successfully. A proof
record covers proof obligations. Source changes that preserve the record
still need review.
