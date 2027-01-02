"""An assert that `saanru contracts` calls proved must never fail, whatever the
inputs, and neither may a `decreases`. assert_fuzz.py SAANRU [runs] [seed]"""
import json
import random
import re
import subprocess
import sys
import tempfile
from pathlib import Path

saanru = str(Path(sys.argv[1]).resolve())
runs = int(sys.argv[2]) if len(sys.argv) > 2 else 40
seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1
EDGE = [0, 1, -1, 2, -2, 3, -3, 5, 7, -7, 10, 12, -13, 100, 9223372036854775807, -9223372036854775807, -9223372036854775808]


def term(r, names, depth=2):
    if depth == 0 or r.random() < .3:
        return r.choice(names) if r.random() < .75 else str(r.randrange(-4, 12))
    a, b = term(r, names, depth - 1), term(r, names, depth - 1)
    return r.choice([f'({a} % {b})', f'({a} / {b})', f'({a} % {b})', f'({a} + {b})', f'({a} - {b})', f'min({a}, {b})',
                     f'max({a}, {b})', f'({a} * {r.randrange(-3, 4)})', f'abs({a})'])


def claim(r, names):
    one = lambda: f'{term(r, names, 1)} {r.choice(["<", "<=", ">", ">=", "==", "!="])} {term(r, names, r.randrange(2))}'
    return r.choice([one, one, lambda: f'{one()} && {one()}', lambda: f'{one()} || {one()}'])()


def body(r, names, depth, pad):
    out, names = [], list(names)
    for _ in range(r.randrange(2, 5)):
        k = r.randrange(5)
        if k == 0 and depth:
            out += [f'{pad}if {claim(r, names)} {{', *body(r, names, depth - 1, pad + '    '), f'{pad}}} else {{', *body(r, names, depth - 1, pad + '    '), f'{pad}}}']
        elif k <= 2:
            n = f'x{len(names)}_{depth}_{r.randrange(10 ** 6)}'
            out.append(f'{pad}let {n} = {term(r, names)};')
            names.append(n)
            if r.random() < .5:                      # what division promises
                a, b = r.choice(names[:3]), r.choice(names[:3])
                q = f'{n}q'
                op = r.choice('/%')
                out.append(f'{pad}let {q} = {a} {op} {b};')
                bound = r.choice([f'{q} < {b}', f'{q} <= {a}', f'{q} >= 0', f'{q} > 0 - {b}', f'abs({q}) < abs({b})', f'{q} <= {b}', f'{q} != {b}',
                                  f'{q} < {b} - 1', f'{q} > 1 - {b}', f'{q} < {a}', f'{q} > 0', f'{q} <= {b} + 5', f'{q} >= 0 - 1'])
                out.append(f'{pad}assert({bound}, "a");')
        else:
            out.append(f'{pad}assert({claim(r, names)}, "a");')
    return out


def recursion(r):
    step = lambda: r.choice(['a - 1', 'a / 2', 'a % b', 'b', 'a', 'a + 1', 'b - 1', 'a - b', 'min(a, b) - 1', '0', 'abs(a) - 1'])
    call = f'g({step()}, {step()}, left - 1)'
    inner = f'g({step()}, {call}, left - 1)' if r.random() < .3 else call
    measure = r.choice(['a', 'b', 'a, b', 'b, a', 'a + b', 'abs(a)', 'a - b', 'a, a + b'])
    return ['fn g(a: i64, b: i64, left: i64) -> i64', f'    requires {{ {r.choice(["a >= 0 && b >= 0", "a >= 0", "b > 0", "true", "a > b"])} }}', f'    decreases {{ {measure} }}', '{',
            f'    if left <= 0 || {claim(r, ["a", "b"])} {{ return {r.choice(["a", "b", "a % 5", "0"])}; }}', f'    {inner}', '}']


found = checked = failed = rejected = 0
why = ''
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / 'p.snru'
    for i in range(runs):
        r = random.Random(f'{seed}-{i}')
        lines = [f'fn f(a: i64, b: i64, c: i64) requires {{ {r.choice(["true", "b > 0", "a >= 0 && b > 0", "b != 0", "a >= 0", "b >= 0", "b >= 0 - 1", "a >= 0 - 1 && b >= 0 - 1", "a >= 0 && b >= 0 - 1"])} }} {{', *body(r, ['a', 'b', 'c'], 2, '    '), '}']
        lines += recursion(r) + ['fn some(x: i64) -> i64 { x }']
        for k in range(40):
            pick = lambda: r.choice(EDGE) if r.random() < .4 else r.randrange(-20, 40)
            lit = lambda n: f'some({n})' if n != -2 ** 63 else 'some(-9223372036854775807) - 1'
            what = f'f({lit(pick())}, {lit(pick())}, {lit(pick())})' if k % 2 else f'let _ = g({lit(pick())}, {lit(pick())}, 12)'
            lines.append(f'fn test_{k}() {{ {what}; }}')
        path.write_text('\n'.join(lines) + '\nfn main() { }\n')
        p = subprocess.run([saanru, 'contracts', path], capture_output=True, text=True)
        if p.returncode:
            rejected, why = rejected + 1, p.stdout + p.stderr
            continue
        status = {}
        for m in re.finditer(r':(\d+):(\d+)  \S.*? (assert|call|ensures|requires) .*\[(\S+?)[:\]]', p.stdout):
            at = (int(m[1]), int(m[2]))
            status[at] = status.get(at, True) and m[4] == 'proved'
            if m[3] == 'assert':
                checked += 1
                found += m[4] == 'proved'
        t = subprocess.run([saanru, 'test', path, '--interp'], capture_output=True, text=True, timeout=600)
        for m in re.finditer(r'assertion failed: [^\n]*\n\s*--> [^\n]*p\.snru:(\d+):(\d+)', t.stdout + t.stderr):
            at = (int(m[1]), int(m[2]))
            failed += 1
            if status.get(at):
                sys.exit(f'{path.read_text()}\nseed {seed}, program {i}: proved, but fails at {at}: {lines[at[0] - 1]}')
if rejected * 4 > runs:
    sys.exit(f'{rejected} of {runs} programs do not compile: {why}')
print(f'{found} of {checked} asserts proved, none of them failed; {failed} failures of others')
