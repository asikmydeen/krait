"""Negative controls. Mutate production text in memory only."""
import contextlib
import io
import unittest

from check import SOURCE, verify


class GuardTests(unittest.TestCase):
    def test_reject_mutations(self):
        source = SOURCE.read_text()
        for old, new, failure in [
            ("*factor >= 0", "*factor <= 0", "adds_up/step: expected unsat, got sat"),
            ("scale >= 0", "scale <= 0", "holds/AtMost: expected unsat, got sat"),
            ("rest.constant < scale", "rest.constant <= scale",
             "holds/AtMost: expected unsat, got sat"),
            ("hi.checked_neg()?", "-hi", "Production rules changed"),
            ("factor.checked_neg()", "Some(*factor)", "Production rules changed"),
        ]:
            with self.subTest(change=new), contextlib.redirect_stdout(io.StringIO()):
                self.assertIn(old, source)
                with self.assertRaisesRegex(SystemExit, failure):
                    verify(source.replace(old, new))


if __name__ == "__main__":
    unittest.main()
