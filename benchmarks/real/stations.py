"""The program of stations.snru the way it is written in Python: a dict, and one core."""
import sys


def show(tenths):
    return f"{'-' if tenths < 0 else ''}{abs(tenths) // 10}.{abs(tenths) % 10}"


def main():
    stations = {}
    with open(sys.argv[1], "rb") as lines:
        for line in lines:
            name, value = line.split(b";")
            value = int(value.replace(b".", b""))
            s = stations.get(name)
            if s is None:
                stations[name] = [value, value, value, 1]
                continue
            if value < s[0]:
                s[0] = value
            if value > s[1]:
                s[1] = value
            s[2] += value
            s[3] += 1
    for name in sorted(stations):
        low, high, total, count = stations[name]
        print(f"{name.decode()}={show(low)}/{show((2 * total + count) // (2 * count))}/{show(high)}")


main()
