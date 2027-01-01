#!/usr/bin/env python3
"""Replay a schema-1 saanru compute --explain certificate using exact integers."""

import argparse
import json
from functools import lru_cache
import operator
import sys

MAX = (1 << 32) - 1
OPS = {
    "+": operator.add,
    "-": operator.sub,
    "*": operator.mul,
    "/": operator.floordiv,
    "%": operator.mod,
    "&": operator.and_,
    "|": operator.or_,
    "^": operator.xor,
    "<<": operator.lshift,
    ">>": operator.rshift,
    "min": min,
    "max": max,
}


class InvalidCertificate(ValueError):
    """The record violates schema or range rules."""


def unique_fields(pairs):
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise InvalidCertificate(f"duplicate JSON key {key!r}")
        obj[key] = value
    return obj


def fields(obj, keys):
    if not isinstance(obj, dict):
        raise InvalidCertificate("expected JSON object")
    if set(obj) != set(keys.split()):
        raise InvalidCertificate(f"expected exactly these fields: {keys}")


def number(n, name, low=0, high=MAX):
    # JSON booleans compare equal to Python integers.
    if type(n) is not int or not low <= n <= high:
        raise InvalidCertificate(f"{name} must be an integer in [{low}, {high}]")
    return n


def interval(op, left, right):
    _a, b = left
    c, d = right
    if op in ("/", "%") and c == 0:
        raise InvalidCertificate("possible zero divisor")
    if op in ("<<", ">>") and d >= 32:
        raise InvalidCertificate("shift count may exceed 31")
    if op == "%":
        return 0, min(b, d - 1)
    if op == "&":
        return 0, min(b, d)
    if op in ("|", "^"):
        return 0, (1 << max(b, d).bit_length()) - 1

    # All remaining operations are monotone in each operand over these
    # nonnegative domains. Extremes occur at corners, even for floor division
    # and for min and max.
    corners = [OPS[op](x, y) for x in left for y in right]
    if min(corners) < 0 or max(corners) > MAX:
        raise InvalidCertificate(f"{left} {op} {right} may leave u32")
    return min(corners), max(corners)


def definition(node, bounds, paired=False):
    i = len(bounds)
    if not isinstance(node, dict) or not isinstance(node.get("op"), str):
        raise InvalidCertificate("expected a value with a string op")
    op = node["op"]
    if paired and i == 1:
        fields(node, "id op line min max")
        number(node["id"], "id", 1, 1)
        number(node["line"], "line", 0, 0)
        if op != "right":
            raise InvalidCertificate("zip requires a second input")
        return 0, MAX
    base = "id op line min max"
    fields(node, base + {"input": "", "const": " value", "split": " args join"}.get(op, " args"))
    number(node["id"], "id", i, i)
    if i == 0:
        if op != "input":
            raise InvalidCertificate("v0 must be the input")
        number(node["line"], "input line", 0, 0)
        return 0, MAX
    number(node["line"], "source line", 1)
    if op == "const":
        k = number(node["value"], "literal")
        return k, k
    if op in ("split", "select_lt"):
        args = node["args"]
        if not isinstance(args, list) or len(args) != (5 if op == "split" else 4):
            raise InvalidCertificate("bad branch arity")
        if op == "select_lt":
            _, _, yes, no = [bounds[number(k, "value", 0, i-1)] for k in args]
            return min(yes[0], no[0]), max(yes[1], no[1])
        x, cutoff, mask, a, b = args
        source = bounds[number(x, "value", 0, i-1)]
        number(cutoff, "cutoff")
        number(mask, "mask")
        number(a, "left divisor", 2)
        number(b, "right divisor", 2)
        if node["join"] not in ("+", "&", "|", "^"):
            raise InvalidCertificate("unsupported recursive join")
        # Inductive invariant 0 <= f(n) <= n. Both calls strictly
        # decrease and their combined bound is at most n.
        return 0, source[1]
    if op not in OPS:
        raise InvalidCertificate(f"unsupported operation {op!r}")
    args = node["args"]
    if not isinstance(args, list) or len(args) != 2:
        raise InvalidCertificate("expected two ordered arguments")
    left, right = (number(arg, "earlier definition", 0, i - 1) for arg in args)
    return interval(op, bounds[left], bounds[right])


def check(record):
    fields(
        record,
        "schema type backend op effects workers grain max_elements result values",
    )
    number(record["schema"], "schema", 1, 1)
    if record["type"] != "u32" or record["effects"] != []:
        raise InvalidCertificate("expected a pure u32 map")
    if record["backend"] not in ("serial", "cpu", "metal", "auto", "mixed", "cuda"):
        raise InvalidCertificate("unknown backend")
    if record["op"] not in ("map", "sum", "scan", "zip"):
        raise InvalidCertificate("unknown compute operation")
    number(record["workers"], "workers", 1, 64)
    for key in ("grain", "max_elements"):
        number(record[key], key, 1)
    if not isinstance(record["values"], list) or not record["values"]:
        raise InvalidCertificate("expected a nonempty values array")
    if record["op"] == "zip" and len(record["values"]) < 2:
        raise InvalidCertificate("missing second input")
    bounds = []
    for i, node in enumerate(record["values"]):
        try:
            derived = definition(node, bounds, record["op"] == "zip")
            claimed = (number(node["min"], "min"), number(node["max"], "max"))
            if claimed != derived:
                raise InvalidCertificate(f"claimed {claimed}, derived {derived}")
            bounds.append(derived)
        except ValueError as error:
            raise InvalidCertificate(f"v{i}: {error}") from error
    result = number(record["result"], "result", 0, len(bounds) - 1)
    return bounds[result]


def evaluate(record, x, right=None):
    """Interpret one lane after check(record) succeeds."""
    values = []
    for node in record["values"]:
        op = node["op"]
        if op == "input":
            value = number(x, "input")
        elif op == "right":
            value = number(right, "right")
        elif op == "const":
            value = node["value"]
        elif op == "select_lt":
            a, b, yes, no = node["args"]
            value = values[yes if values[a] < values[b] else no]
        elif op == "split":
            x_id, cutoff, mask, a, b = node["args"]
            @lru_cache(maxsize=None)
            def tree(n):
                if n <= cutoff:
                    return n & mask
                return OPS[node["join"]](tree(n // a), tree(n // b))
            value = tree(values[x_id])
            tree.cache_clear()
        else:
            left, right = node["args"]
            value = OPS[op](values[left], values[right])
        if not node["min"] <= value <= node["max"]:
            raise InvalidCertificate(f"v{len(values)}: {value} outside certified range")
        values.append(value)
    return values[record["result"]]


def decimal(text):
    if not text.isascii() or not text.isdecimal():
        raise ValueError("expected a decimal u32")
    return number(int(text), "argument")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "certificate", nargs="?", default="-", help="JSON file or - for stdin"
    )
    parser.add_argument(
        "--eval", action="append", default=[], type=decimal, metavar="U32"
    )
    parser.add_argument("--expect", action="append", default=[], metavar="INPUT=OUTPUT")
    parser.add_argument("--right", type=decimal)
    args = parser.parse_args()
    try:
        if args.certificate == "-":
            record = json.load(sys.stdin, object_pairs_hook=unique_fields)
        else:
            with open(args.certificate, encoding="utf-8") as source:
                record = json.load(source, object_pairs_hook=unique_fields)
        low, high = check(record)
        for pair in args.expect:
            x, expected = map(decimal, pair.split("="))
            actual = evaluate(record, x, args.right)
            if actual != expected:
                raise InvalidCertificate(
                    f"input {x}: expected {expected}, got {actual}"
                )
        if args.eval:
            for x in args.eval:
                print(evaluate(record, x, args.right))
        else:
            print(
                f"{len(record['values'])} values verified, result v{record['result']} "
                f"in [{low}, {high}], {len(args.expect)} references matched"
            )
    except (ValueError, OSError, RecursionError) as error:
        sys.exit(f"{args.certificate}: {error}")


if __name__ == "__main__":
    main()
