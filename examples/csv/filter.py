#!/usr/bin/env python3
"""Filters a CSV file of any size with the Saanru library in a few megabytes.

    saanru build csvfilter.snru --lib -o build/csvfilter
    python3 filter.py build/csvfilter.py people.csv --column city --equals Oslo
"""
import argparse
import array
import importlib.util
import sys

TESTS = {"equals": 0, "differs": 1, "contains": 2, "starts": 3}
PROBLEMS = {
    2: "a quote inside an unquoted field", 3: "text after a closing quote", 4: "the file ends inside quotes",
    5: "invalid UTF-8", 6: "not as many fields as in the first row", 7: "the row is too long",
    8: "there is no such column", 9: "a carriage return without a line feed", 10: "an argument is out of range",
}


class CsvError(ValueError):
    def __init__(self, status, offset, row):
        super().__init__(f"{PROBLEMS[status]} (byte {offset}, after {row} rows)")
        self.status, self.offset, self.row = status, offset, row


def load(path):
    spec = importlib.util.spec_from_file_location("csvfilter", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def filter_stream(lib, source, sink, column, test, value, *, delimiter=",", header=True, max_row=1 << 20, chunk=1 << 18):
    """Copies the rows whose column passes the test; returns (rows, kept).

    `source` needs `readinto` and `sink` needs `write`, both for bytes. The
    memory used is twice `chunk + max_row`, however long the input is.
    """
    by_name = isinstance(column, str)
    state = array.array("q", bytes(16 * 8))
    if status := lib.start(state, ord(delimiter), header, -1 if by_name else column, max_row):
        raise CsvError(status, 0, 0)
    # Longer than a row, so that a row that does not fit is known to be too long.
    room, out = memoryview(bytearray(chunk + max_row)), memoryview(bytearray(chunk + max_row))
    name, wanted = column.encode() if by_name else b"", value.encode()
    held, last = 0, False
    while not last:
        count = source.readinto(room[held:])
        last, held = not count, held + (count or 0)
        status = lib.feed(state, room[:held], last, name, TESTS[test], wanted, out)
        used, filled, rows, kept, offset = state[:5]
        sink.write(out[:filled])
        if status:
            raise CsvError(status, offset, rows)
        room[: held - used] = bytes(room[used:held])
        held -= used
    return rows, kept


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("library", help="the csvfilter.py that `saanru build --lib` wrote")
    ap.add_argument("file")
    ap.add_argument("--column", required=True, help="a name in the header")
    ap.add_argument("--delimiter", default=",")
    how = ap.add_mutually_exclusive_group(required=True)
    for test in TESTS:
        how.add_argument("--" + test)
    args = ap.parse_args()
    test = next(t for t in TESTS if getattr(args, t) is not None)
    with open(args.file, "rb", buffering=0) as source:
        try:
            rows, kept = filter_stream(load(args.library), source, sys.stdout.buffer, args.column, test, getattr(args, test), delimiter=args.delimiter)
        except CsvError as e:
            sys.exit(f"error: {e}")
    print(f"kept {kept} of {rows} rows", file=sys.stderr)


if __name__ == "__main__":
    main()
