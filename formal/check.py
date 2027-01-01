"""Check inductive verification conditions for Saanru's Sum certificates."""
import hashlib
import operator
from pathlib import Path
import re

from z3 import And, If, Implies, Ints, Not, Solver, sat, unsat

SOURCE = Path(__file__).resolve().parents[1] / "src/proof.rs"
OPS = {"<": operator.lt, "<=": operator.le, ">": operator.gt, ">=": operator.ge,
       "==": operator.eq, "!=": operator.ne}


def pin(block, digest):
    if hashlib.sha256(block.encode()).hexdigest() != digest:
        raise SystemExit("Production rules changed. Review the translation before re-pinning.")


def rules(source):
    # Extract the comparisons. Pin the remaining manually translated code,
    # including rejection paths and the special zero-scale dispatch.
    start = source.index("/// `constant + sum of factor * symbol`")
    lin = source[start:source.index("\n}\n", source.index("impl Lin {", start)) + 3]
    pin(lin, "8bc685923f9a21279be0febe095ece29deebf420b31ab15974f7edf380650c7b")
    start = source.index("impl View<'_> {")
    view = source[start:source.index("\n}\n", start) + 3]
    guards = []
    for left, right in [("*factor", "0"), ("scale", "0"), ("rest.constant", "scale")]:
        pattern = re.escape(left) + r" ([<>!=]=?|==) " + right
        match = re.search(pattern, view)
        if not match or match[1] not in OPS:
            raise SystemExit("Unsupported guard on " + left)
        guards.append(OPS[match[1]])
        view = view[:match.start(1)] + "@" + view[match.end(1):]
    pin(view, "7ab82dadfbe142f89b48aa67a849130a27bc049de7b4e43f8db99d361fb39446")
    return guards


def check(name, premises, conclusion, expected=unsat):
    solver = Solver()
    solver.set(timeout=10000)
    solver.add(*premises, Not(conclusion))
    result = solver.check()
    if result != expected:
        detail = solver.model() if result == sat else solver.reason_unknown()
        raise SystemExit(f"{name}: expected {expected}, got {result}: {detail}")
    print(name, result)


def verify(source):
    factor_ok, scale_ok, below = rules(source)
    # Values are mathematical integers under one arbitrary valuation.
    # Empty suffixes denote zero. a,b denote the remaining tails after
    # consuming the indicated heads. Equal symbol IDs share value x.
    a, b, c, d, k, x, y = Ints("a b c d k x y")

    def emit(coef, value):
        return If(coef != 0, coef * value, 0)

    def merge(name, left, right, output):
        check("plus/" + name, [], output == left + k * right)

    merge("end", 0, 0, 0 * k)
    merge("left", c*x + a, b, emit(c, x) + (a + k*b))
    merge("equal", c*x + a, d*x + b, emit(c + d*k, x) + (a + k*b))
    merge("right", a, d*y + b, emit(d*k, y) + (a + k*b))
    merge("constant", a, b, a + b*k)
    goal, scale, rest, fact, factor, lo, hi = Ints("goal scale rest fact factor lo hi")
    check("used/low", [lo <= x], lo + (-1)*x <= 0)
    minimum, maximum = -(2**127), 2**127 - 1
    domain = [minimum <= hi, hi <= maximum]
    # checked_neg returns Some precisely when the mathematical result fits.
    available = And(hi != maximum, minimum <= -hi, -hi <= maximum)
    check("used/high-availability", domain,
          available == And(hi != minimum, hi != maximum))
    check("used/high", domain + [x <= hi], Implies(available, -hi + x <= 0))

    # Use::Fact supplies fact <= 0 by the environment hypothesis.
    invariant = rest >= scale * goal
    check("times/init", [rest == 0 + scale*goal], invariant)
    check("adds_up/step", [invariant, fact <= 0, factor_ok(factor, 0)],
          rest + (-factor)*fact >= scale*goal)
    # is_int() leaves an empty term list, so rest denotes rest.constant.
    accepted = [invariant, scale_ok(scale, 0), below(rest, scale)]
    check("holds/AtMost", accepted + [scale != 0], goal <= 0)
    check("holds/contradiction", accepted + [scale == 0, goal == 0], False)


if __name__ == "__main__":
    verify(SOURCE.read_text())
