#!/usr/bin/env python3
"""Tests the CSV filter against an oracle that shares nothing with it.

The oracle below reads whole files with regular expressions. Every random file,
well formed or broken, is also cut into random pieces, which must not change
the result; and Python's `csv` module must agree on the fields.

    python3 check.py build/csvfilter.py --runs 2000
"""
import argparse
import array
import csv
import io
import random
import re
import sys

import filter as host


def oracle(data, column, test, value, delimiter, header, max_row):
    """(status, error offset, output, rows, kept) by the rules in README.md."""
    d = re.escape(delimiter.encode())
    field = re.compile(rb'"((?:[^"]|"")*)"(?!")|([^"\r\n' + d + rb"]*)")
    try:
        data.decode()
        broken = seen = len(data) + 1
    except UnicodeDecodeError as e:
        broken = e.start
        lead = data[broken]
        size = 1 if lead < 0xC2 or lead > 0xF4 else 2 if lead < 0xE0 else 3 if lead < 0xF0 else 4
        seen = min(broken + size, len(data))  # what has to be read to tell
    out, rows, kept, columns, at = b"", 0, 0, None, 0
    first = True
    while at < len(data):
        begin = 3 if at == 0 and data.startswith(b"\xef\xbb\xbf") else at
        i, fields, problem = begin, [], None
        while True:
            m = field.match(data, i)
            if data[i : i + 1] == b'"' and m[1] is None:
                problem = (4, i, len(data) + 1)
                break
            fields.append(m[2] if m[1] is None else m[1].replace(b'""', b'"'))
            i = m.end()
            c = data[i : i + 1]
            if c == delimiter.encode():
                i += 1
            elif c == b"\n" or c == b"":
                i += len(c)
                break
            elif data[i : i + 2] == b"\r\n":
                i += 2
                break
            else:
                kind = 9 if c == b"\r" else 2 if m[1] is None else 3
                problem = (kind, i, i + (2 if kind == 9 else 1))
                break
        # The first problem that reading byte by byte runs into.
        if broken < (problem[1] if problem and problem[0] != 4 else i if not problem else len(data) + 1):
            problem = (5, broken, seen)
        end = problem[2] if problem else i
        if min(end, len(data)) - at > max_row:
            return 7, at, out, rows, kept
        if problem:
            return problem[0], problem[1], out, rows, kept
        if columns not in (None, len(fields)):
            return 6, at, out, rows, kept
        if columns is None:
            columns = len(fields)
            if isinstance(column, str):
                column = fields.index(column.encode()) if column.encode() in fields else columns
            if column >= columns:
                return 8, at, out, rows, kept
        f, v = fields[column], value.encode()
        passed = {"equals": f == v, "differs": f != v, "contains": v in f, "starts": f.startswith(v)}[test]
        if first and header:
            out += data[at:i]
        else:
            rows += 1
            if passed:
                kept += 1
                out += data[at:i]
        first = False
        at = i
    return 0, 0, out, rows, kept


class Pieces(io.RawIOBase):
    """Reads a few bytes at a time."""

    def __init__(self, data, rng, most):
        self.data, self.rng, self.most, self.at = data, rng, most, 0

    def readinto(self, b):
        n = min(len(b), self.rng.randint(1, self.most), len(self.data) - self.at)
        b[:n] = self.data[self.at : self.at + n]
        self.at += n
        return n


def run(lib, case, source, chunk):
    data, column, test, value, delimiter, header, max_row = case
    sink = io.BytesIO()
    try:
        rows, kept = host.filter_stream(lib, source, sink, column, test, value, delimiter=delimiter, header=header, max_row=max_row, chunk=chunk)
        return 0, 0, sink.getvalue(), rows, kept
    except host.CsvError as e:
        return e.status, e.offset, sink.getvalue(), e.row, None


def random_case(rng):
    delimiter = rng.choice(",,,;\t|")
    texts = ["", "a", "Oslo", "os", 'say "hi"', "é", "日本", "😀", "x" * 9, "1,5;2|3\t", "two\nlines", "cr\r\n", " pad ", "\ufeff"]
    columns = rng.randint(1, 4)
    names = [f"c{i}" for i in range(columns)]
    if rng.random() < 0.2:
        names[rng.randrange(columns)] = rng.choice(texts)

    def cell(t):
        if rng.random() < 0.3 or any(c in t for c in '"\r\n' + delimiter):
            return '"' + t.replace('"', '""') + '"'
        return t

    lines = [names] + [[rng.choice(texts) for _ in range(columns)] for _ in range(rng.randint(0, 8))]
    data = b"".join((delimiter.join(map(cell, r)) + rng.choice(["\n", "\n", "\r\n"])).encode() for r in lines)
    if rng.random() < 0.3:
        data = data.rstrip(b"\r\n")
    if rng.random() < 0.1:
        data = b"\xef\xbb\xbf" + data
    broken = rng.random() < 0.6
    if broken:
        raw = bytearray(data)
        for _ in range(rng.randint(1, 3)):
            at = rng.randint(0, len(raw))
            what = rng.random()
            if what < 0.5:
                raw[at:at] = rng.choice([b'"', b"\r", b"\n", b"\xc3", b"\xe0\x80\x80", b"\xed\xa0\x80", b"\xf4\x90\x80\x80", b"\xf0\x9f", b"\xff", b"\0", delimiter.encode()])
            elif what < 0.8:
                del raw[at : at + rng.randint(1, 3)]
            else:
                raw = raw[:at]
        data = bytes(raw)
    header = rng.random() < 0.8
    column = rng.choice(names) if header and rng.random() < 0.7 else rng.randint(0, columns)
    if rng.random() < 0.03 and header:
        column = "no such name"
    max_row = rng.choice([1 << 20, 1 << 20, rng.randint(1, 80)])
    return (data, column, rng.choice(list(host.TESTS)), rng.choice(texts), delimiter, header, max_row), broken


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("library")
    ap.add_argument("--runs", type=int, default=1000)
    ap.add_argument("--seed", type=int, default=1)
    args = ap.parse_args()
    lib = host.load(args.library)
    seen = {}
    for seed in range(args.seed, args.seed + args.runs):
        rng = random.Random(seed)
        case, broken = random_case(rng)
        want = oracle(*case)
        for source, chunk in [(io.BytesIO(case[0]), 1 << 12), (Pieces(case[0], rng, 5), 1), (Pieces(case[0], rng, 40), 16)]:
            got = run(lib, case, source, chunk)
            if got != want[:4] + (want[4] if got[4] is not None else None,):
                print(f"FAIL seed {seed}: {case}\n  wanted {want}\n  got    {got}")
                return 1
        if not broken and want[0] == 0 and b"\xef\xbb\xbf" not in case[0]:
            # Python's reader sees the same rows in what was kept.
            read = lambda b: list(csv.reader(io.StringIO(b.decode(), newline=""), delimiter=case[4], strict=True))
            if any(row not in read(case[0]) for row in read(want[2])) or len(read(want[2])) != want[4] + (case[5] and want[2] != b""):
                print(f"FAIL seed {seed}: Python's csv disagrees on {case}")
                return 1
        seen[want[0]] = seen.get(want[0], 0) + 1
    # The memory belongs to the caller, so every size of it must be safe.
    state = array.array("q", bytes(128))
    data = b"a,b\n1,2\n3,4\n"
    for room in range(len(data) + 1):
        lib.start(state, 44, True, 0, 100)
        out = bytearray(room)
        got = at = 0
        kept = b""
        for _ in range(9):
            got = lib.feed(state, data[at:], True, b"", 1, b"9", out)
            at += state[0]
            kept += out[: state[1]]
        if (got, kept) != ((0, data) if room >= 4 else (1, b"")):
            print(f"FAIL output of {room} bytes: {got} {kept}")
            return 1
    # Every lead byte with every second byte, and every third and fourth.
    tails = [(lead, second, 0x80, 0x80) for lead in range(0x80, 0x100) for second in range(0x100)]
    tails += [(lead, 0x90, x, 0x80) for lead in (0xE1, 0xF1) for x in range(0x100)] + [(0xF1, 0x90, 0x80, x) for x in range(0x100)]
    for tail in tails:
        for size in (2, 3, 4):
            text = bytes(tail[:size])
            if any(c in text for c in b'",\r\n'):
                continue
            try:
                text.decode()
                want = 0
            except UnicodeDecodeError:
                want = 5
            lib.start(state, 44, False, 0, 100)
            if lib.feed(state, text, True, b"", 0, b"", bytearray(4)) != want:
                print(f"FAIL UTF-8: {text}")
                return 1
    lib.start(state, 44, True, -1, 100)
    if lib.feed(state, b"\xef\xbb\xbf", True, b"", 0, b"", bytearray(3)) != 0:
        print("FAIL a byte order mark alone is a header with one empty name")
        return 1
    # `start` sets everything, whatever was there.
    used = array.array("q", [7] * 16)
    lib.start(used, 44, True, 2, 100)
    lib.start(state, 44, True, 2, 100)
    if used != state or lib.start(state, 44, True, 2, 1 << 40) != 0:
        print("FAIL start", used, state)
        return 1
    state[12] = 0
    bad = [lib.feed(state, data, True, b"", 0, b"", bytearray(9)), lib.feed(state, data, True, b"", 7, b"", bytearray(9)),
           lib.feed(state[:3], data, True, b"", 0, b"", bytearray(9)), lib.start(state, 34, True, 0, 9), lib.start(state, 44, False, -1, 9),
           lib.start(state, 44, True, -2, 9), lib.start(state, 44, True, 0, 0), lib.start(state[:15], 44, True, 0, 9),
           lib.start(state, 10, True, 0, 9), lib.start(state, 13, True, 0, 9), lib.start(state, 128, True, 0, 9), lib.start(state, 44, True, 0, 2**40 + 1)]
    lib.start(state, 44, True, 0, 9)
    bad += [lib.feed(state, data, True, b"", test, b"", bytearray(9)) for test in (-1, 4)]
    if bad != [10] * len(bad):
        print("FAIL bad calls:", bad)
        return 1
    missing = set(range(10)) - {1} - set(seen)
    print(f"csv filter: {args.runs} files, each cut 3 ways, agree with the oracle; results by status: {dict(sorted(seen.items()))}")
    if missing and args.runs >= 1000:
        print("FAIL these outcomes were never tested:", missing)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
