"""Check the scalar i64 addition lowering on targets with a 64-bit int64_t."""
import sys
from z3 import And, BitVec, BitVecVal, Extract, Not, SignExt, Solver, sat, unsat


def obligation(name, assumptions, claim, expected=unsat):
    solver = Solver()
    solver.set(timeout=30000)
    solver.add(*assumptions, Not(claim))
    result = solver.check()
    if result != expected:
        detail = solver.model() if result == sat else solver.reason_unknown()
        sys.exit(f"{name}: expected {expected}, got {result}: {detail}")
    print(name, result)


if __name__ == "__main__":
    # Two signed 64-bit operands always have an exact sum in 65 signed bits.
    left, right, low_l, high_l, low_r, high_r = [
        BitVec(n, 64) for n in ("left", "right", "low_l", "high_l", "low_r", "high_r")]
    widen = lambda value: SignExt(1, value)
    minimum, maximum = [BitVecVal(n, 65) for n in (-(2**63), 2**63 - 1)]
    total = widen(left) + widen(right)
    interval = [low_l <= left, left <= high_l, low_r <= right, right <= high_r]
    lower = minimum <= widen(low_l) + widen(low_r)
    upper = widen(high_l) + widen(high_r) <= maximum
    defined = And(minimum <= total, total <= maximum)
    obligation("i64 add / interval implies defined signed C addition", interval + [lower, upper], defined)
    # C's conversions to int64_t preserve these already representable values.
    # The low 64 bits model the C result only after proving definedness.
    obligation("i64 add / defined result equals source", [defined], widen(left + right) == total)
    # Checked addition must report overflow exactly when truncation changes the signed value.
    obligation("i64 add / overflow classification", [], defined == (widen(Extract(63, 0, total)) == total))
    obligation("negative control / missing lower bound", interval + [upper], defined, sat)
    obligation("negative control / missing upper bound", interval + [lower], defined, sat)
    narrowed_left = SignExt(32, Extract(31, 0, left))
    obligation("negative control / narrowing an operand", [defined], widen(narrowed_left + right) == total, sat)
    obligation("negative control / subtraction", [defined], widen(left - right) == total, sat)
