#!/usr/bin/env python3
"""shapes.py DIR ROWS: CSV files of other shapes than that of the benchmark."""
import pathlib
import random
import sys

out, count = pathlib.Path(sys.argv[1]), int(sys.argv[2])
WORDS = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu".split()


def write(name, columns, row):
    r = random.Random(7)
    with open(out / f"{name}.csv", "w", encoding="utf-8", newline="") as f:
        f.write(columns + "\n")
        for i in range(count):
            f.write(row(r, i) + "\n")


letters = "abcdefghijklmnopqrstuvwxyz"
write("short", "id,name,city,price,note", lambda r, i: f"{i % 100},{''.join(r.choices(letters, k=r.randrange(1, 4)))},{r.choice(letters)},{r.randrange(10000)},")
write("long", "id,name,city,price,note", lambda r, i: f"{i},{' '.join(r.choices(WORDS, k=r.randrange(8, 24)))},{r.choice(WORDS)},{r.randrange(10000)},")
write("quoted", "id,name,city,price,note", lambda r, i: f'"{i}","the ""{r.choice(WORDS)}"", {r.choice(WORDS)}","{r.choice(WORDS)}","{r.randrange(10000)}",""')
write("wide", "id,name,price," + ",".join(f"c{k}" for k in range(27)), lambda r, i: f"{i},{r.choice(WORDS)} {r.choice(WORDS)},{r.randrange(10000)}," + ",".join(r.choices(WORDS, k=27)))
write("few", "id,name,city,price,note", lambda r, i: f"{i},{r.choice(WORDS)} {r.choice(WORDS)},{r.choice(WORDS)},{r.randrange(5050)},")
