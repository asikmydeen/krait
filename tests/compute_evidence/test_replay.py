"""Run with python3 -B tests/compute_evidence/test_replay.py [krait]."""

import json
import random
import subprocess
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
TOOL = ROOT / "tools/check_compute.py"
sys.dont_write_bytecode = True
sys.path.insert(0, str(TOOL.parent))
from check_compute import MAX, check, evaluate

KRAIT = ROOT / "target/release/krait"


def compute(name, *flags):
    return subprocess.check_output(
        [KRAIT, "compute", HERE / "maps.kr", "--map", name, *flags],
        text=True,
        timeout=10,
    )


def replay(text, *args):
    return subprocess.run(
        [sys.executable, "-B", TOOL, "-", *args],
        text=True,
        input=text,
        check=False,
        capture_output=True,
        timeout=10,
    )


def mix(x):
    byte = x % 256
    count = (x // 4096) % 8
    mask = (byte * 2**count) | 3
    return (((255 - byte) ^ mask) * 3 + 11) % (1 + count)


def ratio(x):
    return (1 + x % 256) // (1 + x // 16777216)


def binary(op, k, lo=0, hi=MAX):
    return {
        "schema": 1,
        "type": "u32",
        "backend": "cpu",
        "op": "map",
        "effects": [],
        "workers": 1,
        "grain": 1,
        "max_elements": MAX,
        "result": 2,
        "values": [
            {"id": 0, "op": "input", "line": 0, "min": 0, "max": MAX},
            {"id": 1, "op": "const", "value": k, "line": 2, "min": k, "max": k},
            {"id": 2, "op": op, "args": [0, 1], "line": 2, "min": lo, "max": hi},
        ],
    }


class Replay(unittest.TestCase):
    def test_real_certificates(self):
        rng = random.Random(194)
        edges = [0, 1, 255, 256, 0x7FFF, 0x80000000, MAX - 1, MAX]
        inputs = edges + [rng.getrandbits(32) for _ in range(512)]
        for name, reference in [
            ("mix", mix),
            ("ratio", ratio),
            ("earlier", lambda x: x),
            ("mix,ratio", lambda x: ratio(mix(x))),
            ("ratio,mix", lambda x: mix(ratio(x))),
        ]:
            with self.subTest(name=name):
                data = json.loads(compute(name, "--explain"))
                check(data)
                for x in inputs:
                    self.assertEqual(evaluate(data, x), reference(x), (name, x))
                for x in edges:
                    self.assertEqual(int(compute(name, "--eval", str(x))), reference(x))

    def test_all_headers(self):
        for backend in ("cpu", "serial", "auto", "metal", "mixed", "cuda"):
            for op in ("map", "sum", "scan"):
                data = json.loads(
                    compute(
                        "earlier",
                        "--explain",
                        "--backend",
                        backend,
                        "--op",
                        op,
                        "--workers",
                        "64",
                    )
                )
                self.assertEqual(check(data), (0, MAX))
                data["values"][-1]["max"] = 16
                with self.assertRaises(ValueError):
                    check(data)  # unused definition still counts

    def test_zip(self):
        data = json.loads(compute("combine", "--op", "zip", "--explain"))
        check(data)
        self.assertEqual(evaluate(data, 255, 17), 238)
        data["values"][1]["op"] = "input"
        with self.assertRaises(ValueError):
            check(data)

    def test_order_with_equal_bounds(self):
        data = json.loads(compute("ratio", "--explain"))
        p = replay(
            json.dumps(data), "--expect", "255=256", "--eval", "255", "--eval", "0"
        )
        self.assertEqual((p.returncode, p.stdout), (0, "256\n1\n"), p.stderr)
        data["values"][-1]["args"].reverse()
        self.assertEqual(check(data), (0, 256))
        p = replay(json.dumps(data), "--expect", "255=256")
        self.assertEqual(p.returncode, 1)
        self.assertIn("expected 256, got 0", p.stderr)

    def test_invalid_operations(self):
        for op, k in [
            ("+", 1),
            ("-", 1),
            ("*", 2),
            ("/", 0),
            ("%", 0),
            ("<<", 1),
            ("<<", 32),
            (">>", 32),
            (">>", MAX),
            ("**", 1),
        ]:
            with self.subTest(op=op, k=k), self.assertRaises(ValueError):
                check(binary(op, k))
        data = binary("-", MAX)
        data["values"][2]["args"].reverse()
        self.assertEqual(check(data), (0, MAX))
        self.assertEqual(evaluate(data, 3), MAX - 3)
        data["values"][2]["args"].reverse()
        with self.assertRaises(ValueError):
            check(data)

    def test_boundary_ranges(self):
        for op, k, upper in [
            (">>", 31, 1),
            ("<<", 0, MAX),
            ("%", 1, 0),
            ("|", 0, MAX),
            ("^", MAX, MAX),
            ("*", 0, 0),
        ]:
            self.assertEqual(check(binary(op, k, hi=upper)), (0, upper))
        for op in ("|", "^"):
            data = binary(op, 0, hi=0)
            data["values"][2]["args"] = [1, 1]
            self.assertEqual(check(data), (0, 0))
        for op in ("%", "/", ">>", "<<"):
            data = binary(op, 0)
            data["values"][2]["args"] = [1, 0]
            with self.assertRaises(ValueError):
                check(data)

    def test_bad_headers(self):
        for key, value in [
            ("schema", True),
            ("schema", 2),
            ("type", "i32"),
            ("op", "sort"),
            ("backend", "unknown"),
            ("effects", ["io"]),
            ("workers", 65),
            ("workers", False),
            ("max_elements", MAX + 1),
            ("grain", 0),
            ("result", -1),
            ("result", 3),
            ("result", 1.0),
            ("values", []),
            ("extra", 1),
        ]:
            data = binary("+", 0)
            data[key] = value
            with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                check(data)

    def test_bad_definitions(self):
        for i, change in [
            (0, {"min": 1}),
            (0, {"op": "const", "value": 0}),
            (0, {"id": False}),
            (1, {"op": "input"}),
            (1, {"value": -1}),
            (1, {"value": MAX + 1}),
            (1, {"value": 4}),
            (1, {"line": 0}),
            (1, {"args": []}),
            (2, {"id": 1}),
            (2, {"args": [0]}),
            (2, {"args": [1, 0, 1]}),
            (2, {"args": [-1, 0]}),
            (2, {"args": [2, 1]}),
            (2, {"args": [3, 0]}),
            (2, {"args": [False, 1]}),
            (2, {"args": "01"}),
            (2, {"max": 4}),
            (2, {"max": 2}),
            (2, {"min": 0.0}),
            (2, {"min": 4}),
            (2, {"op": []}),
        ]:
            data = binary("&", 3, 0, 3)
            data["values"][i].update(change)
            with self.subTest(i=i, change=change), self.assertRaises(ValueError):
                check(data)

    def test_bad_json(self):
        valid = json.dumps(binary("+", 0))
        for text in [
            valid[:-1],
            valid.replace('"schema":', '"schema":1,"schema":'),
            valid.replace('"id": 1', '"id": 1,"id": 1'),
            "null",
        ]:
            p = replay(text)
            self.assertEqual(p.returncode, 1)
            self.assertNotIn("Traceback", p.stderr)


if __name__ == "__main__":
    if len(sys.argv) > 1 and not sys.argv[1].startswith("-"):
        KRAIT = Path(sys.argv.pop(1)).resolve()
    unittest.main()
