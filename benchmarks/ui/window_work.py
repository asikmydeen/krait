"""Replay real coordinate hits on transformed and overlapping nodes and verify work counters."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
WINDOW = ROOT / "tests/ui/window"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="saanru-window-work-") as directory:
        work = Path(directory)
        binary = work / "graphics"
        subprocess.run([args.compiler.resolve(), "build", WINDOW / "graphics.snru", "-o", binary,
                        "--cc-flags", "-DSAANRU_UI_ALLOCATIONS"], check=True)
        # The original replay also takes screenshots for the raster oracle. This run checks picking.
        trace = ";".join(s for s in (WINDOW / "graphics.txt").read_text().splitlines()
                         if s and not s.startswith("shot "))
        env = dict(os.environ, SAANRU_UI_WORK="1", SAANRU_UI_PLAY=trace, SAANRU_UI_KEYS="linux")
        pictures = work / "pictures"
        pictures.mkdir()
        subprocess.run([sys.executable, WINDOW / "graphics.py", "make", pictures], check=True)
        result = subprocess.run([binary, pictures], cwd=work, env=env, capture_output=True, text=True, timeout=120)
        if result.returncode:
            raise RuntimeError(result.stderr)
        assert result.stdout == (WINDOW / "graphics_expected.txt").read_text(), result.stdout
        rows = [dict((key, int(value)) for key, value in re.findall(r'(\w+)=(\d+)', line))
                for line in result.stderr.splitlines() if line.startswith("ui work ")]
        hits = [r for r in rows if r["hit_queries"]]
        assert hits and all(r["hit_visits"] >= r["hit_queries"] for r in hits), rows
        assert all((r["shaped_texts"] or r["shaped_bytes"] == 0) for r in rows), rows
        assert any(r["allocations"] and r["allocation_bytes"] for r in rows), rows
        print(json.dumps({"events": len(rows), "picking_events": len(hits),
                          "max_visits_in_one_event": max(r["hit_visits"] for r in hits),
                          "text_cache_misses": sum(r["shaped_texts"] for r in rows),
                          "value_allocation_requests": sum(r["allocations"] for r in rows)}))


if __name__ == "__main__":
    main()
