#!/usr/bin/env python3
"""Checks the arithmetic of `saanru proofs -o evidence.json`, without the compiler.

Every proof in the file is a sum of facts with factors. This adds each one up with
exact integers and compares. A fact that is an invariant has to be proved in the file
as well. It is written from the description in docs/TRUST.md
and shares no code with Saanru. What it does not do is derive the claims and facts
from the program: `saanru proofs file.snru --verify evidence.json` does that.

usage: python3 check_evidence.py evidence.json...
"""
import json
import sys


class Wrong(Exception):
    pass


def number(j):
    if isinstance(j, bool) or not isinstance(j, (int, str)):
        raise Wrong(f"not an integer: {j!r}")
    return int(j)


def limit(symbol, which):
    """None where a symbol has no limit: then no proof may use one."""
    return number(symbol[which]) if which in symbol else None


def total(claim):
    """A sum as {symbol: factor}, with its constant under None."""
    out = {None: number(claim[2])}
    for symbol, factor in claim[1]:
        out[number(symbol)] = out.get(number(symbol), 0) + number(factor)
    return out


def add(a, k, b):
    for symbol, factor in b.items():
        a[symbol] = a.get(symbol, 0) + k * factor


def at_most_zero(claim, proof, part):
    """`scale * claim` minus the facts leaves a constant smaller than `scale`. Facts
    are at most 0, so the claim is below 1, and it is an integer. With scale 0 the
    facts contradict each other, and anything follows."""
    _, scale, uses = proof
    scale = number(scale)
    rest = {None: 0}
    if scale:
        add(rest, scale, total(claim))
    for what, which, factor in uses:
        which, factor = number(which), number(factor)
        if factor < 0:
            raise Wrong("a negative factor turns a fact around")
        if what == "fact":
            fact = part["facts"][which]
            if fact[0] != "<=0":
                raise Wrong("adds up something that is no inequality")
            add(rest, -factor, total(fact))
        elif what == "low":
            add(rest, -factor, {which: -1, None: number(part["symbols"][which][0])})
        elif what == "high":
            add(rest, -factor, {which: 1, None: -number(part["symbols"][which][1])})
        else:
            raise Wrong(f"unknown kind of fact {what!r}")
    left = {s: k for s, k in rest.items() if k and s is not None}
    if scale < 0 or left or rest[None] >= scale:
        raise Wrong(f"does not add up: {left or rest[None]} is left")


def shifted(claim, sign):
    """For `x != 0`: the claim `x >= 1` (sign -1) or `x <= -1` (sign 1)."""
    return ["<=0", [[s, sign * number(k)] for s, k in claim[1]], sign * number(claim[2]) + 1]


def check(claim, proof, part):
    how = proof[0]
    if how == "sum" and (number(proof[1]) == 0 or claim[0] == "<=0"):
        at_most_zero(claim, proof, part)
    elif claim[0] == "!=0" and how == "known":
        fact = part["facts"][number(proof[1])]
        here, there = total(claim), total(fact)
        if fact[0] != "!=0" or here not in (there, {s: -k for s, k in there.items()}):
            raise Wrong("refers to another fact")
    elif claim[0] == "!=0" and how in ("above", "below"):
        check(shifted(claim, -1 if how == "above" else 1), proof[1], part)
    elif claim[0] == "all" and how == "all":
        if len(claim[1]) != len(proof[1]):
            raise Wrong("proves another number of claims")
        for c, p in zip(claim[1], proof[1]):
            check(c, p, part)
    elif claim[0] == "any" and how == "pick":
        i = number(proof[1])
        if not 0 <= i < len(claim[1]):
            raise Wrong("picks a claim that is not there")
        check(claim[1][i], proof[2], part)
    else:
        raise Wrong(f"a proof by {how!r} of a claim {claim[0]!r}")


def check_file(path):
    with open(path) as f:
        evidence = json.load(f)
    if evidence.get("saanru_evidence") != 1:
        raise Wrong("not a file of evidence, or one of another version")
    proofs = unproved = 0
    for function in evidence["functions"]:
        place = lambda o: (o["file"], o["line"], o["col"])
        kept = {place(o) for o in function["obligations"] if o["kind"] == "invariant" and o["status"] == "proved"}
        for o in function["obligations"]:
            if o["status"] != "proved":
                unproved += 1
                continue
            if not o["parts"]:
                raise Wrong(f"{function['function']}, line {o['line']}: nothing shows `{o['text']}`")
            for p in o["parts"]:
                if any(f["because"] == "invariant" and place(f) not in kept for f in p["facts"]):
                    raise Wrong(f"{function['function']}, line {o['line']}, `{o['text']}`: rests on an invariant that is not proved")
                part = {
                    "facts": {number(f["id"]): f["claim"] for f in p["facts"]},
                    "symbols": {number(s["id"]): (limit(s, "low"), limit(s, "high")) for s in p["symbols"]},
                }
                try:
                    check(p["claim"], p["proof"], part)
                except (Wrong, KeyError, IndexError, TypeError, ValueError) as e:
                    raise Wrong(f"{function['function']}, line {o['line']}, `{o['text']}` ({o['id']}): {e!r}")
            proofs += 1
    return proofs, unproved


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    for path in sys.argv[1:]:
        try:
            proofs, unproved = check_file(path)
        except (Wrong, KeyError, TypeError, ValueError, OSError) as e:
            sys.exit(f"{path}: {e}")
        print(f"{path}: {proofs} proofs add up, {unproved} obligations are left to run time")


if __name__ == "__main__":
    main()
