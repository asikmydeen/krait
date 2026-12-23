import array

import spans

data = bytes(range(256)) * 4
print(spans.total(data), spans.total(bytearray(data)), spans.total(memoryview(data)[1:3]), spans.total(b""))
out = bytearray(6)
print(spans.copy(b"a\0b\xff", memoryview(out)[1:5]), out)
xs = array.array("d", [1, 2.5])
spans.scale(xs, 2)
print(list(xs), spans.squares(4), spans.squares(0), spans.echo(b"x\0y"), spans.keeps(data), data[0])
ints = array.array("i", [1, 2])
spans.replaces(ints, 2)
print(list(ints), spans.takes(array.array("H", [65535])))
fs = array.array("f", [0.1, 3])
print(spans.halves(fs) == array.array("f", [0.05, 0.05]), fs == array.array("f", [0.05, 1.5]))
print(spans.sums(array.array("Q", [2**63, 0]), 2**63 - 1))
for call in (
    lambda: spans.sums(array.array("Q", [2**63]), 2**63),
    lambda: spans.sums(array.array("Q", [1]), -1),
    lambda: spans.sums(array.array("q", [1]), 1),
    lambda: spans.copy(b"abc", bytearray(2)),
    lambda: spans.copy(b"abc", b"abc"),
    lambda: spans.total(array.array("i", [1])),
    lambda: spans.total(memoryview(data)[::2]),
    lambda: spans.scale([1.0], 2.0),
    lambda: spans.replaces(ints, 5),
):
    try:
        print("BAD", call())
    except Exception as e:
        print(type(e).__name__, str(e).split(" (")[0])
