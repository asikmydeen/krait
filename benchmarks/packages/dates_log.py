import sys
from datetime import datetime, timedelta, timezone

later = timedelta(minutes=90)
sundays = 0
with open(sys.argv[1], encoding="utf-8") as f:
    for line in f:
        t = datetime.fromisoformat(line.rstrip("\n")).astimezone(timezone.utc) + later
        if t.isoweekday() == 7:
            sundays += 1
        print(t.strftime("%d.%m.%Y %H:%M:%S"))
print(sundays)
