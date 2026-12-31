"""Independent byte oracle and the evaluator's corpus for the status-streak task."""
from itertools import groupby, product
import random

# Each exposes just one starter fault, so a partially repaired task still fails.
CONTROLS = (b"ok\nfail\nok", b"okay")


def expected(data):
    rows = data.split(b"\n")
    if not rows[-1]:
        rows.pop()
    runs = []
    for good, group in groupby(enumerate(rows, 1), lambda item: item[1] == b"ok"):
        if good:
            start, _ = next(group)
            runs.append((1 + sum(1 for _ in group), start))
    length, start = max(runs, default=(0, 0))
    return f"{start} {length}\n".encode()


def corpus(seed):
    symbols = [b"ok", b"", b"okay", b"OK"]
    cases = [b"", b"ok\nfail\nok", b"ok ", b"\nok\nok\n", b"ok\n" * 4096]
    for count in range(1, 4):
        for rows in product(symbols, repeat=count):
            for ending in (b"", b"\n"):
                cases.append(b"\n".join(rows) + ending)
    rng = random.Random(seed)
    symbols += [b"ok\x00", b"ok\r", "✓".encode(), b" ok", b"ok", b"ok"]
    for _ in range(40):
        rows = rng.choices(symbols, k=rng.randint(1, 100))
        cases.append(b"\n".join(rows) + rng.choice([b"", b"\n"]))
    return list(dict.fromkeys(cases))
