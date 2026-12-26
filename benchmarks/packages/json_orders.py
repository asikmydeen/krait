import json
import sys

with open(sys.argv[1], encoding="utf-8") as f:
    orders = json.load(f)
all = 0
out = []
for order in orders:
    total = 0
    for item in order["items"]:
        total += item["count"] * item["price"]
    all += total
    if total > 50000:
        order["total"] = total
        out.append(order)
print(json.dumps(out, ensure_ascii=False, separators=(",", ":")))
print(all)
