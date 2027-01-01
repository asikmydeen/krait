"""Beyond atlas capacity, both requested frames include a cached icon and later UI paint."""
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "pictures"))
from pictures import pixels


for path, button in zip(sys.argv[1:], [(37, 99, 235), (249, 115, 22)]):
    width, rows = pixels(path)
    scale = width / 360
    for x, y, want in [(12, 30, (220, 38, 38)), (305, 55, button)]:
        got = rows[int(y * scale)][int(x * scale)]
        assert max(abs(a - b) for a, b in zip(got, want)) <= 3, (path, x, y, got, want)
