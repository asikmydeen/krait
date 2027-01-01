"""Random recursive programs: the machine for the GPU against normal code.

    fuzz.py <saanru> [programs] [seed] [--metal]

Each program runs natively, in the interpreter now and then, and as the machine
on the host with limits so small that tasks split, sleep, wait for records and
run out of space all the time. With --metal it also runs on the GPU.
"""
import os
import random
import re
import subprocess
import sys
import tempfile
from pathlib import Path

args = [a for a in sys.argv[1:] if a != '--metal']
saanru = str(Path(args[0]).resolve())
count = int(args[1]) if len(args) > 1 else 60
seed = int(args[2]) if len(args) > 2 else 1
metal = '--metal' in sys.argv
INTS = ['u8', 'u16', 'u32', 'u64', 'i8', 'i16', 'i32', 'i64']
MOST = {t: 2 ** (int(t[1:]) - (t[0] == 'i')) - 1 for t in INTS}


class Gen:
    def __init__(self, rng):
        self.r = rng
        self.n = 0
        self.types = INTS + ['bool', 'P', 'E', 'T', '(u32, i64)', '[i32; 3]']
        self.fns = [(f'f{i}', [rng.choice(self.types) for _ in range(rng.randint(0, 3))], rng.choice(self.types)) for i in range(rng.randint(1, 3))]

    def name(self):
        self.n += 1
        return f'x{self.n}'

    def lit(self, t):
        r = self.r
        if t in MOST:
            top = MOST[t]
            v = r.choice([0, 1, 2, 3, 7, top, top - 1, r.randint(0, top), r.randint(0, min(top, 100))])
            return f'({v} as {t})' if t[0] == 'u' or r.random() < .7 or not v else f'(-{v} as {t})'
        return {'bool': lambda: r.choice(['true', 'false']),
                'P': lambda: f'P {{ a: {self.lit("u16")}, b: {self.lit("i64")}, c: {self.lit("bool")} }}',
                'E': lambda: r.choice(['E::None', f'E::One({self.lit("u64")})', f'E::Two({self.lit("i32")}, {self.lit("bool")})']),
                'T': lambda: r.choice([f'T::Leaf({self.lit("i64")})', f'T::Node(T::Leaf({self.lit("i64")}), {self.lit("u8")}, T::Leaf(1))']),
                '(u32, i64)': lambda: f'({self.lit("u32")}, {self.lit("i64")})',
                '[i32; 3]': lambda: f'[{self.lit("i32")}, {self.lit("i32")}, {self.lit("i32")}]'}[t]()

    def expr(self, t, env, depth=2):
        r = self.r
        have = [n for n, u, _ in env if u == t]
        if depth <= 0 or r.random() < .2:
            return r.choice(have) + ('.clone()' if t == 'T' else '') if have and r.random() < .8 else self.lit(t)
        sub = lambda u: self.expr(u, env, depth - 1)
        pick = r.random()
        if self.calls > 0 and pick < .3:
            fns = [f for f in self.fns if f[2] == t]
            if fns:
                self.calls -= 1
                f = r.choice(fns)
                return f'{f[0]}({", ".join(["d - 1"] + [sub(u) for u in f[1]])})'
        if pick < .4:
            return f'(if {sub("bool")} {{ {sub(t)} }} else {{ {sub(t)} }})' if r.random() < .5 else self.match(t, env, depth)
        if t in MOST:
            top = MOST[t]
            small = r.choice([3, 7, 100, 50])
            wrap = lambda e: f'({e} % ({small} as {t}))'
            return r.choice([
                lambda: f'({wrap(sub(t))} + {wrap(sub(t))})' if small * 2 <= top else sub(t),
                lambda: f'({sub(t)} & {sub(t)})', lambda: f'({sub(t)} | {sub(t)})', lambda: f'({sub(t)} ^ {sub(t)})',
                lambda: f'({sub(t)} / ({r.randint(1, 9)} as {t}))', lambda: f'({sub(t)} >> {r.randint(0, 9)})',
                lambda: f'((({sub(t)} % (11 as {t})) * ({sub(t)} % (11 as {t}))))', lambda: f'({sub(r.choice(INTS))} as {t})',
                lambda: f'min({sub(t)}, {sub(t)})', lambda: f'max({sub(t)}, {sub(t)})',
                lambda: f'({sub(t)} - {sub(t)})' if r.random() < .1 else sub(t),
                lambda: f'(({sub(t)} << {r.randint(0, 4)}) as {t})',
                lambda: f'({sub("P")}.b as {t})', lambda: f'(help({sub("i64")} % 1000, {sub("bool")}) as {t})',
            ])()
        if t == 'bool':
            u = r.choice(INTS)
            return r.choice([
                lambda: f'({sub(u)} {r.choice(["<", "<=", "==", "!=", ">", ">="])} {sub(u)})',
                lambda: f'({sub("bool")} && {sub("bool")})', lambda: f'({sub("bool")} || {sub("bool")})',
                lambda: f'!{sub("bool")}', lambda: f'({sub("E")} == {sub("E")})'])()
        if t == 'P':
            return f'P {{ a: {sub("u16")}, b: {sub("i64")}, c: {sub("bool")} }}'
        if t == 'E':
            return r.choice([lambda: f'E::One({sub("u64")})', lambda: f'E::Two({sub("i32")}, {sub("bool")})'])()
        if t == 'T':
            return f'T::Node({sub("T")}, {sub("u8")}, {sub("T")})'
        if t == '(u32, i64)':
            return f'({sub("u32")}, {sub("i64")})'
        return f'[{sub("i32")}, {sub("i32")}, {sub("i32")}]'

    def match(self, t, env, depth):
        sub = lambda u, more=(): self.expr(u, env + list(more), depth - 1)
        a, b = self.name(), self.name()
        return self.r.choice([
            lambda: f'(match {sub("E")} {{ E::None => {sub(t)}, E::One({a}) => {sub(t, [(a, "u64", 0)])}, E::Two({a}, {b}) => {sub(t, [(a, "i32", 0), (b, "bool", 0)])} }})',
            lambda: f'(match {sub("u8")} {{ 0 | 1 => {sub(t)}, 7 => {sub(t)}, _ => {sub(t)} }})',
            lambda: f'(match {sub("T")} {{ T::Leaf({a}) => {sub(t, [(a, "i64", 0)])}, T::Node({a}, _, {b}) => {sub(t, [(a, "T", 0), (b, "T", 0)])} }})',
            # Arms that are tried one after the other.
            lambda: f'(match {sub("i32")} {{ {a} @ 0..=9 if {sub("bool", [(a, "i32", 0)])} => {sub(t, [(a, "i32", 0)])}, ..0 | 100.. => {sub(t)}, {a} => {sub(t, [(a, "i32", 0)])} }})',
            lambda: f'(match ({sub("P")}) {{ P {{ a: 0..=99, b: {a}, .. }} => {sub(t, [(a, "i64", 0)])}, P {{ c: true, a: {a}, .. }} if {sub("bool", [(a, "u16", 0)])} => {sub(t, [(a, "u16", 0)])}, {b} => {sub(t, [(b, "P", 0)])} }})',
            lambda: f'(match ({sub("E")}, {sub("u8")}) {{ (E::One({a} @ 1..), 0..=127) => {sub(t, [(a, "u64", 0)])}, (E::Two({a}, true) | E::Two({a}, _), _) if {sub("bool", [(a, "i32", 0)])} => {sub(t, [(a, "i32", 0)])}, (_, {b}) => {sub(t, [(b, "u8", 0)])} }})',
            lambda: f'(match {sub("T")} {{ T::Node(T::Leaf({a}), _, {b}) | T::Node({b}, _, T::Leaf({a})) => {sub(t, [(a, "i64", 0), (b, "T", 0)])}, T::Node(_, 1.., T::Node({a}, {b}, _)) => {sub(t, [(a, "T", 0), (b, "u8", 0)])}, {a} => {sub(t, [(a, "T", 0)])} }})'])()

    def block(self, env, ret, depth, pad):
        r, out, env = self.r, [], list(env)
        for _ in range(r.randint(1, 3)):
            kind = r.random()
            change = [(n, t) for n, t, m in env if m]
            if kind < .06:
                a, b = self.name(), self.name()
                out.append(f'let ({a}, P {{ b: {b}, .. }}) = ({self.expr("i32", env, 1)}, {self.expr("P", env, 1)});')
                env += [(a, 'i32', 0), (b, 'i64', 0)]
            elif kind < .45:
                t, n, m = r.choice(self.types), self.name(), r.random() < .5
                out.append(f'let {"mut " if m else ""}{n}: {t} = {self.expr(t, env)};')
                env.append((n, t, m))
            elif kind < .6 and change:
                n, t = r.choice(change)
                out.append(f'{n}[{self.expr("u8", env, 1)} % 3] = {self.expr("i32", env)};' if t == '[i32; 3]' and r.random() < .7
                           else f'{n}.b = {self.expr("i64", env)};' if t == 'P' and r.random() < .6 else f'{n} = {self.expr(t, env)};')
            elif kind < .75 and depth:
                out.append(f'if {self.expr("bool", env)} {{\n{self.block(env, ret if r.random() < .3 else None, depth - 1, pad + "    ")}{pad}}}'
                           + (f' else {{\n{self.block(env, None, depth - 1, pad + "    ")}{pad}}}' if r.random() < .5 else ''))
            elif depth:
                i, s, t = self.name(), self.name(), r.choice(['u64', 'i64', 'u32', 'i32'])
                inner = env + [(i, 'u32', 0)]
                first = self.lit(t) if r.random() < .3 else f'(5 as {t})'
                step = f'{s} = {s} + {self.expr(t, inner)} % (1000 as {t});' if r.random() < .8 else f'{s} = {s} ^ {self.expr(t, inner)};'
                more = self.block(inner, None, 0, pad + '    ') if r.random() < .5 else ''
                leave = f'{pad}    if {self.expr("bool", inner, 1)} {{ {r.choice(["break", "continue"])}; }}\n' if r.random() < .25 else ''
                bump = f'{pad}    {i} = {i} + 1;\n'
                out.append(f'let mut {i}: u32 = 0;\n{pad}let mut {s}: {t} = {first};\n{pad}while {i} < {r.randint(1, 4)} {{\n{bump if leave else ""}{leave}{more}{pad}    {step}\n{"" if leave else bump}{pad}}}')
                env.append((s, t, 0))
        if ret:
            out.append(f'return {self.expr(ret, env)};')
        return ''.join(f'{pad}{s}\n' for s in out)

    def program(self):
        r = self.r
        text = ('struct P { a: u16, b: i64, c: bool }\nenum E { None, One(u64), Two(i32, bool) }\nenum T { Leaf(i64), Node(T, u8, T) }\n'
                'fn bump(x: &mut i64, by: i64) { *x = *x + by; }\n'.replace('*x', 'x') +
                'fn help(x: i64, up: bool) -> i64 {\n    let mut y = x;\n    let mut i = 0;\n    while i < 3 {\n        if up { bump(&mut y, i); } else { y = y - i; }\n        i = i + 1;\n    }\n    return y;\n}\n')
        for name, ps, ret in self.fns:
            env = [(f'p{i}', t, 0) for i, t in enumerate(ps)]
            self.calls = 0
            base = self.expr(ret, env, 1)
            self.calls = r.randint(1, 4)
            params = ', '.join(['d: u32'] + [f'{n}: {t}' for n, t, _ in env])
            text += f'fn {name}({params}) -> {ret} {{\n    if d == 0 {{ return {base}; }}\n{self.block(env, ret, 2, "    ")}}}\n'
        # What goes in and comes out are integers.
        text += 'fn size(t: &T) -> u64 {\n    match t { T::Leaf(x) => { return ((x & 65535) as u64); }, T::Node(a, n, b) => { return (size(&a) * 3 + size(&b) + (n as u64)) % 1000003; } }\n}\n'
        calls = []
        for name, ps, ret in self.fns:
            digest = {'bool': 'if v { 1 } else { 0 }', 'P': '((v.a as u64) * 31) ^ (v.b as u64)', 'T': 'size(&v)',
                      'E': 'match v { E::None => 1, E::One(x) => x, E::Two(x, y) => if y { x as u64 } else { 3 } }',
                      '(u32, i64)': '(v.0 as u64) ^ (v.1 as u64)', '[i32; 3]': '((v[0] as u64) ^ ((v[1] as u64) >> 3)) ^ (v[2] as u64)'}.get(ret, 'v as u64')
            text += f'fn go_{name}(d: u32) -> u64 {{\n    let v = {name}(d, {", ".join(self.lit(t) for t in ps)});\n    let r: u64 = {digest};\n    return r;\n}}\n'.replace(', )', ')')
            calls += [f'go_{name}']
        text += 'fn main() {\n' + ''.join(f'    println({c}({d}));\n' for d in (0, 1, 3, self.r.randint(4, 7)) for c in calls) + '}\n'
        return text, calls


def run(cmd, env=None, limit=20):
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=limit, env=dict(os.environ, **(env or {})))
    except subprocess.TimeoutExpired:
        return None
    return p.returncode, p.stdout, p.stderr


tried = refused = slow = traps = 0
reports = {}
with tempfile.TemporaryDirectory() as tmp:
    src, exe = Path(tmp) / 'p.snru', Path(tmp) / 'p'
    i = 0
    while tried < count:
        i += 1
        rng = random.Random(seed * 100003 + i)
        text, calls = Gen(rng).program()
        src.write_text(text)
        built = run([saanru, 'build', str(src), '--gpu', ','.join(calls), '-o', str(exe)], limit=60)
        if built is None or built[0]:
            refused += 1
            why = (built[2] if built else 'timeout')
            if 'failed with' in why or 'panicked' in why or 'internal' in why or 'cannot run on the GPU' in why and 'it mixes `u64`' not in why:
                Path('gpu_fuzz_failure.snru').write_text(text)
                sys.exit(f'seed {seed}, program {i}: does not build, see gpu_fuzz_failure.snru\n{why[-1500:]}')
            if refused > 20 * count + 100:
                sys.exit('too few programs are accepted: ' + why)
            continue
        want = run([str(exe)], {'SAANRU_GPU': 'off'}, 5)
        if want is None:
            slow += 1
            continue
        tried += 1
        traps += want[0] != 0
        modes = [{'SAANRU_GPU': 'host', 'SAANRU_GPU_LANES': str(rng.choice([1, 3, 64])), 'SAANRU_GPU_FIRST': '2', 'SAANRU_GPU_BUDGET': str(rng.choice([2, 5, 40, 3000])),
                  'SAANRU_GPU_RECORDS': str(rng.choice([64, 1024, 65536])), 'SAANRU_GPU_STACK': str(rng.choice([1, 256]))} for _ in range(3)]
        if metal:
            modes += [{'SAANRU_GPU': 'metal', 'SAANRU_GPU_LANES': '1024'},
                      {'SAANRU_GPU': 'auto', 'SAANRU_GPU_FIRST': str(rng.choice([2, 20, 200])), 'SAANRU_GPU_LANES': str(rng.choice([64, 4096]))}]
        same = lambda got: got is not None and got[:2] == want[:2]
        if tried % 5 == 0 and want[0] == 0 and not same(run([saanru, 'run', '--interp', str(src)])):
            Path('gpu_fuzz_failure.snru').write_text(text)
            sys.exit(f'seed {seed}, program {i}: the interpreter differs, see gpu_fuzz_failure.snru')
        for m in modes:
            got = run([str(exe)], dict(m, SAANRU_GPU_REPORT='1'), 60)
            if not same(got):
                Path('gpu_fuzz_failure.snru').write_text(text)
                sys.exit(f'seed {seed}, program {i}: {m} differs, see gpu_fuzz_failure.snru (--gpu {",".join(calls)})\nwant {want}\ngot {got}')
            for how in re.findall(r'^gpu: \w+: (.*?), [\d.]+ ms', got[2], re.M):
                key = (m['SAANRU_GPU'], how)
                reports[key] = reports.get(key, 0) + 1
print(f'{tried} programs agree ({traps} stop with an error, {refused} were not valid, {slow} too slow)')
for (mode, how), n in sorted(reports.items()):
    print(f'  {mode}: {how}: {n}')
if not reports or sum(n for (_, how), n in reports.items() if how.startswith('done')) < sum(reports.values()) / 2:
    sys.exit('too few calls were done by the machine')
