"""Random recursive programs: --parallel must print what the serial build prints,
including which run-time error comes first. fuzz.py SAANRU [runs] [seed]"""
import os
import random
import subprocess
import sys
import tempfile
from pathlib import Path

saanru = Path(sys.argv[1]).resolve()
runs = int(sys.argv[2]) if len(sys.argv) > 2 else 20
seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1


def expression(r, calls):
    """Combines the calls, in some order of evaluation, into one value."""
    if len(calls) == 1:
        k = r.randrange(6)
        c = calls[0]
        return [c, c, f'({c} + {r.randrange(9)})', f'abs({c})', f'({c} % {r.randrange(2, 99)})', f'(n + {c})'][k]
    cut = r.randrange(1, len(calls))
    a, b = expression(r, calls[:cut]), expression(r, calls[cut:])
    return r.choice([f'({a} + {b})', f'({a} - {b})', f'max({a}, {b})', f'min({a}, {b})', f'({a} ^ {b})',
                     f'pick({a}, {b})', f'({a} * 3 % 1009 + {b})'])


def program(r):
    steps = [r.randrange(1, 4) for _ in range(r.randrange(2, 5))]
    trap = r.random() < .6
    where = [r.randrange(1, 60) for _ in range(2)]
    call = [f'f(n - {d}, (s * {r.randrange(3, 99)} + {r.randrange(9)}) % 100003, v)' for d in steps]
    base = 'v[s % len(v)] + s % 5'
    if trap:
        kind = r.choice(['v[s % len(v) + len(v) * (1 / (1 + s % 2))]', '100 / (s % 97 - 13)', '9223372036854775800 + s % 50'])
        base = f'if s % {r.choice([501, 5003, 40009])} == {where[0]} {{ {kind} }} else {{ {base} }}'
    lines = []
    if r.random() < .5:
        for i, c in enumerate(call):
            lines.append(f'    let a{i} = {c};')
        value = expression(r, [f'a{i}' for i in range(len(call))])
    else:
        value = expression(r, call)
    check = f'    if n == {r.randrange(1, 9)} && s % {r.choice([997, 20011])} == {where[1]} {{ assert(false, int_to_str(s)); }}\n' if trap and r.random() < .5 else ''
    depth = {2: 27, 3: 17, 4: 13}[len(steps)] * min(3, sum(steps)) // len(steps)
    return f'''mod std;
use std::vec::Vec;
fn pick(a: i64, b: i64) -> i64 {{ if a % 2 == 0 {{ a }} else {{ b }} }}
fn f(n: i64, s: i64, v: &Vec<i64>) -> i64 {{
    if n <= 0 {{ return {base}; }}
{check}{chr(10).join(lines)}
    ({value}) % 1000003
}}
fn main() {{
    let mut v = std::vec::new(4, 0);
    for i in 0..7 {{ v.push(i * i); }}
    for i in 0..3 {{ println(f({min(depth, 26)} + i, i * 77 + 1, &v)); }}
}}
'''


def family(r):
    """Functions that call each other, some lending variables of their own, with
    calls between them that have to wait for a result."""
    names = [f'f{i}' for i in range(r.randrange(1, 4))]
    trap = r.random() < .5
    text = 'struct Tally { calls: i64, last: i64 }\nfn pick(a: i64, b: i64) -> i64 { if a % 2 == 0 { a } else { b } }\n'
    for k, name in enumerate(names):
        body, values, own = [], ['s'], 0
        for i in range(r.randrange(1, 4)):
            # Now and then two calls get the same variable, or one is read beside a call.
            lent = []
            for _ in range(r.choice([1, 2, 2, 3])):
                if own and r.random() < .2:
                    lent.append(f'&mut t{r.randrange(own)}')
                elif r.random() < .15:
                    lent.append('t')
                else:
                    body.append(f'let mut t{own} = Tally {{ calls: 0, last: s }};')
                    lent.append(f'&mut t{own}')
                    own += 1
            to = names[(k + 1) % len(names)]
            made = [f'{r.choice([to, to, *names])}(n - {r.randrange(2, 5)}, ({r.choice(values)} * {r.randrange(3, 99)} + {j}) % 100003, {t})'
                    for j, t in enumerate(lent)]
            if r.random() < .5:
                new = []
                for j, c in enumerate(made):
                    if r.random() < .8:
                        body.append(f'let a{i}_{j} = {c};')
                        new.append(f'a{i}_{j}')
                    else:
                        body.append(f'{c};')
                values += new
            else:
                extra = [f't{r.randrange(own)}.last'] if own and r.random() < .3 else []
                body.append(f'let a{i} = {expression(r, made + extra)} % 1000003;')
                values.append(f'a{i}')
        if trap:
            body.insert(r.randrange(len(body) + 1), f'if s % {r.choice([997, 5003, 20011])} == {r.randrange(1, 60)} {{ assert(false, int_to_str(s)); }}')
        total = ' + '.join([f't{i}.calls' for i in range(own)] + ['1'])
        last = ' ^ '.join([f't{i}.last' for i in range(own)] + ['s'])
        lines = '\n    '.join(['if n <= 0 { t.calls = t.calls + 1; return s % 1009; }', *body, f't.calls = (t.calls + {total}) % 1000003;',
                               f't.last = {last};', f'({" ^ ".join(values)}) % 1000003'])
        text += f'fn {name}(n: i64, s: i64, t: &mut Tally) -> i64 {{\n    {lines}\n}}\n'
    main = f'for i in 0..3 {{ println(f0({r.randrange(10, 19)} + i, i * 77 + 1, &mut t), t.calls, t.last); }}'
    return text + f'fn main() {{\n    let mut t = Tally {{ calls: 0, last: 0 }};\n    {main}\n}}\n'


def run(exe, threads):
    p = subprocess.run([exe], capture_output=True, text=True, timeout=120, env=dict(os.environ, SAANRU_THREADS=str(threads)))
    return p.returncode, p.stdout, p.stderr


failed = forked = 0
with tempfile.TemporaryDirectory() as tmp:
    for i in range(runs):
        r = random.Random(f'{seed}-{i}')
        grown = i % 2 == 1
        text = family(r) if grown else program(r)
        path = Path(tmp) / 'p.snru'
        path.write_text(text)
        for name, extra in (('serial', []), ('parallel', ['--parallel', '--emit-c', Path(tmp) / 'p.c'])):
            subprocess.run([saanru, 'build', path, '-o', Path(tmp) / name, *extra], check=True, capture_output=True)
        forks = 'saanru_job__task' in (Path(tmp) / 'p.c').read_text()
        assert forks or grown, text
        forked += grown and forks
        want = run(Path(tmp) / 'serial', 1)
        failed += want[0] != 0
        for threads in (1, 2, 3, 8, 8, 18):
            got = run(Path(tmp) / 'parallel', threads)
            if got != want:
                sys.exit(f'{text}\nseed {seed}, program {i}, {threads} threads:\n{got}\nserial:\n{want}')
print(f'{runs} recursive programs agree with their serial build, {failed} of them end in an error')
if runs > 20 and forked < runs / 8:
    sys.exit(f'only {forked} of the programs with several functions fork')
