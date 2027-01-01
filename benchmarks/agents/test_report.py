"""Regression tests for the comparison printed by trial.py report."""
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

TRIAL = Path(__file__).with_name('trial.py')


def run(lang, seed, outcome='pass', cost=1):
    return dict(model='m', task='bank', seed=seed, lang=lang, outcome=outcome,
                cost=cost, seconds=10, turns=None, codes={})


def report(*rounds):
    with tempfile.TemporaryDirectory() as folder:
        files = []
        for i, rows in enumerate(rounds):
            path = Path(folder) / f'{i}.jsonl'
            path.write_text(''.join(json.dumps(r) + '\n' for r in rows))
            files.append(path)
        return subprocess.run([sys.executable, '-B', TRIAL, 'report', *files],
                              text=True, capture_output=True)


class ReportTest(unittest.TestCase):
    def test_only_matched_runs_contribute_to_comparisons(self):
        result = report([run('saanru', 1, 'wrong output', 3), run('rust', 1),
                         run('saanru', 2), run('rust', 2), run('rust', 3)],
                        [run('saanru', 3), run('saanru', 1)])
        self.assertEqual(result.returncode, 0, result.stderr)
        matched, all_runs = result.stdout.split('All recorded runs')
        self.assertIn('2 pairs. Unmatched runs: 3.', matched)
        self.assertIn('| m | saanru | 1/2 | 2.000 | 4.000 | 10 | — |', matched)
        self.assertIn('| m | rust | 2/2 | 1.000 | 1.000 |', matched)
        self.assertIn('-50 points', matched)
        self.assertIn('| m | saanru | 3/4 |', all_runs)

    def test_zero_passes_and_rounds_without_controls(self):
        result = report([run('saanru', 1, 'too slow')], [run('rust', 1)])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('0 pairs. Unmatched runs: 2.', result.stdout)
        self.assertIn('| m | saanru | 0/1 | 1.000 | — |', result.stdout)
        self.assertNotIn('points', result.stdout)

    def test_duplicate_attempt_is_ambiguous(self):
        result = report([run('saanru', 1), run('saanru', 1)])
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('duplicate saanru run', result.stderr)


if __name__ == '__main__':
    unittest.main()
