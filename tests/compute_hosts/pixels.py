import sys
from array import array
from unittest import TestCase
from saanru_compute import Compute

check = TestCase()
lib = Compute(sys.argv[1])
try:
    src = array("I", [0, 0x12345678, 0xFFFFFFFF, 0x100])
    dst = array("I", [42] * 5)
    check.assertRaises(ValueError, lib.map_into, src, dst[:3])
    check.assertRaises(TypeError, lib.map_into, src, bytearray(16))
    check.assertRaises(RuntimeError, lib.map_into, src, src)
    lib.map_into(src, dst)
    check.assertEqual(list(dst), [0, 7396, 65025, 1, 42])
    lib.map_into(array("I"), array("I"))
    check.assertRaises(RuntimeError, lib.map_into, dst, dst[:])
finally:
    lib.shutdown()
