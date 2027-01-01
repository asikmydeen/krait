# Replaying compute range certificates

`tools/check_compute.py` checks the scalar map in a schema-1
`saanru compute --explain` record. It uses Python's standard library and exact
integer arithmetic. The checker runs without Saanru, a native compiler or a GPU.

## Check a map

From the repository root, pass a JSON file or pipe one record to stdin.
This example extracts the green byte and subtracts it from 255.

```sh
saanru compute examples/compute/pixels.snru --map green,invert_byte --explain |
  python3 tools/check_compute.py --expect 0=255 --expect 65280=0 --eval 256
```

The command prints `254`. Each `--expect INPUT=OUTPUT` compares one lane
with a known answer. Each `--eval INPUT` prints one result in argument order
after all checks pass. Use decimal u32 values. Without `--eval`, the tool
prints a summary. A malformed certificate, unsupported operation, invalid
interval or reference mismatch gives a nonzero exit code and a diagnostic
on stderr.

```sh
python3 tools/check_compute.py certificate.json --expect 4294967295=0
```

## What the checker proves

The checker validates the schema, u32 type, empty effects, backend, operation
and launch parameter ranges. It rejects duplicate JSON keys, extra or missing
fields, and booleans or floats in integer fields.

Value 0 is the first input with interval [0, 4294967295]. For zip, value 1 is the second input with the same bounds. Use --right to supply its value. Each subsequent
value has its array position as ID and is a literal, an operation on two
earlier IDs, a `select_lt` on four, or a `split` on one. Repeated operands are
legal. The checker visits every definition, including unused ones. The explicit result ID can refer to any
defined value, even the input.

For each definition the checker derives a fresh interval from the previously
derived bounds. Both endpoints must equal the certificate exactly. For
operand intervals [a, b] and [c, d], it applies these rules.

| Operation | Derived interval or check |
| --- | --- |
| Addition, subtraction, multiplication, floor division, shifts | Take the minimum and maximum of the four endpoint combinations. Reject any result outside u32. |
| Division and remainder | Require c > 0. Remainder has bounds [0, min(b, d − 1)]. |
| Both shifts | Require d < 32 before evaluating any shift. Left shift cannot discard high bits. |
| Bitwise AND | [0, min(b, d)] |
| Bitwise OR and XOR | [0, 2^k − 1], where k is the bit length of max(b, d), including k = 0 for zero. |
| `min` | [min(a, c), min(b, d)] |
| `max` | [max(a, c), max(b, d)] |
| `select_lt` with args [p, q, yes, no] | For arms in [a, b] and [c, d]: [min(a, c), max(b, d)]. The value is `yes` if p < q, otherwise `no`. |
| `split` with args [n, cutoff, mask, p, q] | Require p ≥ 2 and q ≥ 2. For n in [a, b]: [0, b]. |

The corner rule works because each of those operations is monotone in each
argument on its admitted domain. The checker derives `min` and `max` with the same
corner rule, and the compiler from the formulas above. The resulting bounds can be conservative.
Concrete replay also checks every intermediate value against its interval.

## Added to schema 1

`min` and `max` are new. Each takes two arguments. The compiler writes them for the builtins, and
for an `if` whose arms are the two values it compares, such as `if x < 255 { x } else { 255 }`. It
wrote `select_lt` for that before, with wider bounds. All six comparisons become `select_lt`:
`a <= b` is `b < a` with the arms exchanged, and `a == b` takes two of them.

The schema number stays 1, because nothing that existed has changed its meaning. Older
certificates still verify. A checker from before this addition rejects a record that contains
`min` or `max` as an unsupported operation.

## What still needs independent evidence

An internally valid graph can describe the wrong program. For example, two
operands with the same positive bounds can be swapped in a division without
changing its interval. Use reference pairs derived from the intended behavior
to detect such changes. Finite examples cannot establish source equivalence.

The record describes the fused scalar map even for `sum` and `scan`.
The checker does not verify source locations against a file, lowering from
Saanru, generated code, reduction or scan logic, scheduling, or backend execution.

## Regression tests

```sh
python3 -B tests/compute_evidence/test_replay.py /path/to/saanru
```

The suite uses the supplied CLI to generate real records and compare edge
inputs with `--eval`. It also compares maps and compositions against
independent Python formulas on boundary and seeded random inputs. Negative
tests cover malformed JSON, def-use errors, changed intervals, bounds of `min` and `max`
that are off by one, unsafe arithmetic, operand reversal and mismatched reference outputs.
`select_lt.json` is a certificate from before `min` and `max`, and has to keep verifying.
Backend cases only request explanations and require no device.
