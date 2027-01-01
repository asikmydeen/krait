# Value-dependent function contracts

A concrete free function can constrain a parameter using its own value and
earlier parameters. The return constraint names the returned value `result`.
See [index.snru](../examples/refinements/index.snru).

```saanru
fn at(length: i64 where { length > 0 }, index: i64 where { 0 <= index && index < length }) -> i64 where { result > 0 && result <= length } {
    return length - index;
}
```

The compiler lowers these clauses to preconditions and postconditions.
Each constrained argument needs a proof at the call site. The body must
establish the result constraint. Unknown proofs fail the check, even with
`--no-check`. A function value cannot erase argument obligations. This
feature leaves the underlying scalar representation and ABI unchanged.

## Universal checks over finite ranges

[forall.snru](../examples/refinements/forall.snru) uses
`forall i in 0..4 { n > i }` to require all four comparisons. The endpoints
are nonnegative integer literals. The upper endpoint is excluded. The
range must contain 1 through 256 values. Use a scalar predicate without
calls or nested binders. Expansion is limited to 8192 syntax nodes.
The formatter prints the expanded balanced conjunction. This changes the
spelling on a format round trip.

For symbolic laws with explicit substitutions see [laws](LAWS.md).
For the scope of the arithmetic certificate checks see [formal checks](FORMAL.md).
Neither mechanism provides unrestricted dependent types or arbitrary
quantification over functions.
