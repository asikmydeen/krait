"""Run with python3 -B tests/compute_evidence/test_replay.py [saanru]."""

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

SAANRU = ROOT / "target/release/saanru"


def compute(name, *flags):
    return subprocess.check_output(
        [SAANRU, "compute", HERE / "maps.snru", "--map", name, *flags],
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


def cap(x):
    return min(x % 4096, 255)


def pick(x):
    a, b = x % 256, x // 256 % 256
    return a * 256 | cap(b) if a < b else 65535 - cap(x)


def clamp(x):
    return sorted((16, x, 235))[1] - 16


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
            ("pick", pick),
            ("clamp", clamp),
            ("clamp,pick", lambda x: pick(clamp(x))),
        ]:
            with self.subTest(name=name):
                data = json.loads(compute(name, "--explain"))
                check(data)
                for x in inputs:
                    self.assertEqual(evaluate(data, x), reference(x), (name, x))
                for x in edges:
                    self.assertEqual(int(compute(name, "--eval", str(x))), reference(x))

    def test_certificate_from_before_min_and_max(self):
        # Written by the compiler of commit 1a6e5b1 for `pick`. Its branches are
        # all `select_lt`, with the joined bounds of both arms.
        text = (HERE / "select_lt.json").read_text()
        data = json.loads(text)
        ops = [node["op"] for node in data["values"]]
        self.assertEqual(ops.count("select_lt"), 3)
        self.assertFalse({"min", "max"} & set(ops))
        self.assertEqual(check(data), (0, 65535))
        for x in [0, 1, 254, 255, 256, 513, 65280, 0x12345678, MAX]:
            self.assertEqual(evaluate(data, x), pick(x))
        p = replay(text, "--expect", "513=258", "--expect", "1=65534")
        self.assertEqual(p.returncode, 0, p.stderr)
        now = json.loads(compute("pick", "--explain"))
        self.assertEqual([n["op"] for n in now["values"]].count("min"), 2)

    def test_min_and_max(self):
        def ranges(op, lo, hi):
            """`op` of a value in [4, 19] and one in [10, 17]."""
            data = binary("&", 15)
            data["values"].pop()
            data["result"] = 9
            for name, args, low, high in [
                (4, None, 4, 4),
                ("&", [0, 1], 0, 15),
                ("+", [3, 2], 4, 19),
                (8, None, 8, 8),
                ("%", [3, 5], 0, 7),
                (10, None, 10, 10),
                ("+", [6, 7], 10, 17),
                (op, [4, 8], lo, hi),
            ]:
                kind = {"op": name, "args": args} if args else {"op": "const", "value": name}
                node = {"id": len(data["values"]), "line": 1, "min": low, "max": high}
                data["values"].append({**node, **kind})
            return data

        for op, of, lo, hi in [("min", min, 4, 17), ("max", max, 10, 19)]:
            data = ranges(op, lo, hi)
            self.assertEqual(check(data), (lo, hi))
            for x in range(40):
                self.assertEqual(evaluate(data, x), of(x % 16 + 4, x % 16 % 8 + 10))
            for low, high in [(lo - 1, hi), (lo + 1, hi), (lo, hi - 1), (lo, hi + 1), (4, 19)]:
                with self.subTest(op=op, bounds=(low, high)), self.assertRaises(ValueError):
                    check(ranges(op, low, high))
            for args in [[], [4], [4, 8, 4], [4, 8, 4, 8], [4, 9], [4, True], "48"]:
                data = ranges(op, lo, hi)
                data["values"][-1]["args"] = args
                with self.subTest(op=op, args=args), self.assertRaises(ValueError):
                    check(data)
        self.assertEqual(check(binary("min", 255, 0, 255)), (0, 255))
        self.assertEqual(check(binary("max", 255, 255, MAX)), (255, MAX))
        # The bounds of `select_lt` stay the join of both arms.
        data = binary("select_lt", 255)
        data["values"][2]["args"] = [0, 1, 0, 1]
        self.assertEqual(check(data), (0, MAX))
        data["values"][2]["max"] = 255
        with self.assertRaises(ValueError):
            check(data)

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
        SAANRU = Path(sys.argv.pop(1)).resolve()
    unittest.main()
