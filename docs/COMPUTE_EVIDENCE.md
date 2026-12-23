# Replaying compute range certificates

`tools/check_compute.py` checks the scalar map in a schema-1
`krait compute --explain` record. It uses Python's standard library and exact
integer arithmetic. The checker runs without Krait, a native compiler or a GPU.

## Check a map

From the repository root, pass a JSON file or pipe one record to stdin.
This example extracts the green byte and subtracts it from 255.

```sh
krait compute examples/compute/pixels.kr --map green,invert_byte --explain |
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
value has its array position as ID and is a literal or a binary operation
on two earlier IDs. Repeated operands are legal. The checker visits every
definition, including unused ones. The explicit result ID can refer to any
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

The corner rule works because each of those operations is monotone in each
argument on its admitted domain. The resulting bounds can be conservative.
Concrete replay also checks every intermediate value against its interval.

## What still needs independent evidence

An internally valid graph can describe the wrong program. For example, two
operands with the same positive bounds can be swapped in a division without
changing its interval. Use reference pairs derived from the intended behavior
to detect such changes. Finite examples cannot establish source equivalence.

The record describes the fused scalar map even for `sum` and `scan`.
The checker does not verify source locations against a file, lowering from
Krait, generated code, reduction or scan logic, scheduling, or backend execution.

## Regression tests

```sh
python3 -B tests/compute_evidence/test_replay.py /path/to/krait
```

The suite uses the supplied CLI to generate real records and compare edge
inputs with `--eval`. It also compares five maps and compositions against
independent Python formulas on boundary and seeded random inputs. Negative
tests cover malformed JSON, def-use errors, changed intervals, unsafe arithmetic,
operand reversal and mismatched reference outputs. Backend cases only request
explanations and require no device.
