"""Report nearest-rank percentiles and median within-pair differences in ms."""
from collections import defaultdict
import json
import math
import statistics
import sys

groups = defaultdict(list)
for line in sys.stdin:
    record = json.loads(line)
    groups[record["count"]].extend(record["ms"])
for n, rows in sorted(groups.items()):
    print(n, len(rows), "pairs")
    for name in ("bend", "saanru"):
        values = sorted(row[name] for row in rows)
        print(name, *(round(values[math.ceil(p*len(values))-1], 3) for p in (.5, .95)))
    print("median bend minus saanru", round(statistics.median(
        row["bend"] - row["saanru"] for row in rows), 3))
