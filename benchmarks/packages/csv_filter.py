import csv
import sys

with open(sys.argv[1], encoding="utf-8", newline="") as f:
    r = csv.reader(f)
    names = next(r)
    id, name, price = names.index("id"), names.index("name"), names.index("price")
    w = csv.writer(sys.stdout, lineterminator="\n")
    kept = 0
    for row in r:
        if int(row[price]) < 5000:
            continue
        w.writerow([row[price], row[id], row[name]])
        kept += 1
print(kept)
