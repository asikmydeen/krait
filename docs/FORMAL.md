# Checking linear certificates

Run from the repository root with Python and z3-solver (tested with Z3 5.5.0).

```sh
python3 -B formal/check.py
python3 -B formal/test_guards.py
```

The first command checks 12 verification conditions by asking Z3 for a
counterexample to each. Only `unsat` passes. The second changes Rust text in
memory. Reversing either sign guard or allowing equality at the final threshold
must yield a counterexample. Removing either checked negation must trip the source pin.

## Statement and assumptions

Fix an integer valuation of symbols satisfying the referenced symbol bounds and
every referenced `AtMost` fact. Interpret a `Lin` as its constant plus the sum
of coefficient times symbol value. For the modeled `View::holds` Sum arms in
[src/proof.rs](../src/proof.rs), the checked exit conditions establish that

- accepting a nonzero-scale Sum for `AtMost(l)` implies the value of l is at most zero
- accepting a zero-scale Sum is impossible under such a valuation, whatever the claim

The High conditions cover every i128 bound. The checker rejects i128::MAX
(the no-upper-bound sentinel) and i128::MIN (checked negation fails).
Z3 checks this exact availability condition and the inequality on success.
Successful checked arithmetic is interpreted as exact integer arithmetic.
Overflow returning None, invalid references and wrong fact kinds reject in
the modeled paths. No claim is made that the caller establishes these premises.

## How the conditions correspond to Rust

1. `Lin::plus` consumes a left head, both equal heads, or a right head.
   The left and right equations also cover an exhausted opposite list.
   The parenthesized tail expression uses the induction hypothesis on fewer
   remaining terms. The empty pair contributes zero. Equal heads use the same
   symbol value. `emit` models skipping a zero coefficient. The constant is
   combined separately. These equations concern evaluation only.
2. `View::used` returns an assumed inequality for Fact, or constructs
   lo − x or x − hi. The bound conditions check their signs.
3. `Lin::times` starts from the default zero form. At every prefix of the
   `adds_up` loop the invariant is **rest ≥ scale × goal**, in evaluated
   values. Subtracting factor × fact preserves it by the step condition.
   This is induction over uses, with no certificate length bound.
4. `is_int()` means there are no terms. The residual value therefore equals
   the constant compared against scale. The two exit conditions use integer
   discreteness and the zero-scale dispatch's default goal respectively.

## Trust boundary

[The script](../formal/check.py) reads the factor, scale and residual comparisons
from Rust. SHA-256 pins cover the Lin definition and implementation and the View
implementation with those three operators masked. On drift, inspect the diff,
update the equations and tests as needed, then recompute the corresponding
digest over the exact selected text. Unrelated edits inside those blocks can
also invalidate a pin.

Z3 checks the arithmetic base, step and exit obligations. The translation of
control flow, the correspondence of list operations to the induction cases,
and their composition by induction are manual. The pins detect edits and do
not verify that translation. This is not a Rust semantics proof. It does not
check fact generation, the other proof constructors, canonical ordering,
termination, compiler lowering or runtime check removal.
