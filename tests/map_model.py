#!/usr/bin/env python3
"""Compares `std::map` with a Python dict on random programs: values, order,
removal, keys written in each way, and enough of them to grow the table several
times."""
import random
import subprocess
import sys
import tempfile
from pathlib import Path

BIN = Path(__file__).resolve().parent.parent / "target/release/krait"


def case(seed):
    r = random.Random(seed)
    size = r.choice([3, 9, 20, 200])
    keys = ["", "é", "a b"] + [f"k{i}" for i in range(size)]
    model, code, want = {}, [], []
    grow = 0.55

    def text(k):
        return r.choice([f'"{k}"', f'str_from("{k}")', f'&str_from("{k}")'])

    for _ in range(r.randrange(5, 40 + 2 * size)):
        # A map that shrinks again after it got its table is a case of its own.
        if r.random() < 0.05:
            grow = r.choice([0.1, 0.3, 0.55, 0.7])
        k, op = r.choice(keys), r.random()
        if grow < 0.55 and op >= grow and op < 0.6 and model:
            k, op = r.choice(list(model)), 0.6
        elif op < grow:
            op = 0
        if op < 0.55:
            v = r.randrange(-99, 99)
            code.append(f"m.insert({text(k)}, {v});")
            model[k] = v
        elif op < 0.7:
            code.append(f"println(m.remove({text(k)}));")
            want.append(str(k in model).lower())
            model.pop(k, None)
        else:
            code.append(f"println(m.get({text(k)}), m.contains({text(k)}), m.len());")
            want.append(f"{model.get(k, 0)} {str(k in model).lower()} {len(model)}")
    code.append('for i in 0..m.len() { println(format("[{}] {}", [m.key_at(i), int_to_str(m.value_at(i))])); }')
    want += [f"[{k}] {v}" for k, v in model.items()]
    return "mod std;\nfn main() {\n let mut m = std::map::new();\n " + "\n ".join(code) + "\n}\n", "".join(w + "\n" for w in want)


def main():
    runs = int(sys.argv[1]) if len(sys.argv) > 1 else 30
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "case.kr"
        for seed in range(runs):
            text, want = case(seed)
            path.write_text(text)
            for how in ([], ["--interp"]):
                r = subprocess.run([str(BIN), "run", str(path), *how], capture_output=True, text=True, timeout=60)
                if (r.returncode, r.stdout) != (0, want):
                    print(f"FAIL (map model) seed {seed} {how}: {r.stderr[:500]}\n{text}\nwanted {want}\ngot {r.stdout}")
                    return 1
    print(f"map model: {runs} programs behaved like a dict")
    return 0


if __name__ == "__main__":
    sys.exit(main())
