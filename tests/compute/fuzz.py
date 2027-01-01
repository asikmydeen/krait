"""Random maps from everything a map accepts, each compared between --eval, the
replay of its certificate, the interpreter, some built programs and a model.

usage: python3 -B tests/compute/fuzz.py SAANRU [--runs N] [--seed S] [--metal]"""
import argparse
from array import array
from concurrent.futures import ThreadPoolExecutor
import json
import operator
from pathlib import Path
import random
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'tools'))
from check_compute import check, evaluate

parser = argparse.ArgumentParser()
parser.add_argument('compiler', type=Path)
parser.add_argument('--runs', type=int, default=80)
parser.add_argument('--seed', type=int, default=41)
parser.add_argument('--metal', action='store_true')
parser.add_argument('--cuda', action='store_true')
args = parser.parse_args()
compiler = args.compiler.resolve()

MAX = 2**32 - 1
COMPARE = {'<': operator.lt, '<=': operator.le, '>': operator.gt, '>=': operator.ge, '==': operator.eq, '!=': operator.ne}
LITERALS = [0, 1, 2, 7, 8, 100, 255, 256, 65535, 2**31, MAX]


class Node:
    """An expression: its text, its value for the variables of a call, and a
    range that holds it. The ranges keep every operation inside u32."""
    def __init__(self, text, value, low, high):
        self.text, self.value, self.low, self.high = text, value, low, high


class Scope:
    """What a block sees. `own` are the buffers it may write to."""
    def __init__(self, scalars, buffers=(), own=(), closure=None):
        self.scalars, self.buffers, self.own, self.closure = dict(scalars), dict(buffers), set(own), closure

    def arm(self, writes):
        return Scope(self.scalars, self.buffers, self.own if writes else (), self.closure)

    def free(self, rng):
        """A name that is not visible here. Arms next to each other reuse them."""
        taken = {*self.scalars, *self.buffers, self.closure and self.closure[0]}
        return rng.choice([n for n in (f't{i}' for i in range(40)) if n not in taken][:3])


class Maker:
    def __init__(self, rng):
        self.rng = rng
        self.functions = []

    def variable(self, scope):
        name = self.rng.choice(sorted(scope.scalars))
        return Node(name, lambda env: env[name], *scope.scalars[name])

    def atom(self, scope):
        if self.rng.random() < 0.7:
            return self.variable(scope)
        k = self.rng.choice(LITERALS + [self.rng.getrandbits(self.rng.randint(1, 32))])
        return Node(str(k), lambda env: k, k, k)

    def extreme(self, scope, name, x, y):
        """min or max: the builtin, or a branch on two atoms in some spelling."""
        of, pick = (min, min) if name == 'min' else (max, max)
        low, high = pick(x.low, y.low), pick(x.high, y.high)
        shadowed = scope.closure and scope.closure[0] == name
        atoms = all(n.text.isalnum() for n in (x, y))
        if shadowed and not atoms or not shadowed and self.rng.random() < 0.6 or not atoms:
            if shadowed:
                return None
            text = f'{name}({x.text}, {y.text})'
        else:
            op = self.rng.choice(['<', '<=', '>', '>='])
            first, second = (x, y) if (op[0] == '<') == (name == 'min') else (y, x)
            text = f'(if {x.text} {op} {y.text} {{ {first.text} }} else {{ {second.text} }})'
        return Node(text, lambda env: of(x.value(env), y.value(env)), low, high)

    def at_most(self, scope, x, k):
        """`x` bounded by k, which is one less than a power of 2."""
        if x.high <= k:
            return x
        bound = Node(str(k), lambda env: k, k, k)
        if x.text.isdigit():
            return bound
        return self.rng.random() < 0.5 and self.extreme(scope, 'min', x, bound) \
            or Node(f'({x.text} & {k})', lambda env: x.value(env) & k, 0, k)

    def at_least(self, x, k):
        if x.low >= k:
            return x
        if x.text.isdigit():
            return Node(str(k), lambda env: k, k, k)
        return Node(f'max({x.text}, {k})', lambda env: max(x.value(env), k), max(x.low, k), max(x.high, k))

    def expr(self, scope, depth):
        rng = self.rng
        if depth == 0 or rng.random() < 0.15:
            return self.atom(scope)
        kind = rng.choice(['+', '-', '*', '/', '%', '&', '|', '^', '<<', '>>', 'min', 'max', 'min', 'max',
                           'if', 'if', 'if', 'if', 'block', 'call', 'read'])
        if kind == 'if':
            return self.branch(scope, depth)
        if kind == 'block':
            text, value, low, high = self.block(scope.arm(False), depth - 1, self.give)
            return Node(f'({{ {text} }})', lambda env: value(dict(env)), low, high)
        if kind == 'read' and scope.buffers:
            name = rng.choice(sorted(scope.buffers))
            i = rng.randrange(len(scope.buffers[name]))
            return Node(f'buffer_get({name}, {i})', lambda env: env[name][i], *scope.buffers[name][i])
        x, y = self.expr(scope, depth - 1), self.expr(scope, depth - 1)
        if kind in ('call', 'read'):
            callables = self.functions + ([scope.closure] if scope.closure else [])
            if not callables:
                return x
            name, value, low, high = rng.choice(callables)
            return Node(f'{name}({x.text}, {y.text})', lambda env: value(env, x.value(env), y.value(env)), low, high)
        if kind in ('min', 'max'):
            y = y if not y.text.isdigit() or not x.text.isdigit() else self.variable(scope)
            return self.extreme(scope, kind, x, y) or x
        # A literal alone has no type yet, so one operand is a variable.
        if x.text.isdigit():
            x = self.variable(scope)
        if kind == '+' and x.high + y.high > MAX:
            x, y = self.at_most(scope, x, 2**31 - 1), self.at_most(scope, y, 2**31 - 1)
        if kind == '*' and x.high * y.high > MAX:
            x, y = self.at_most(scope, x, 65535), self.at_most(scope, y, 65535)
        if kind == '-' and x.low < y.high:
            k = rng.choice([1, 15, 255])
            x, y = self.at_least(x, k), self.at_most(scope, y, k)
        if kind in '/%':
            y = self.at_least(y, 1)
        if kind == '<<':
            x, y = self.at_most(scope, x, 65535), self.at_most(scope, y, 15)
        if kind == '>>':
            y = self.at_most(scope, y, 31)
        low, high, value = {
            '+': (x.low + y.low, x.high + y.high, operator.add),
            '-': (x.low - y.high, x.high - y.low, operator.sub),
            '*': (x.low * y.low, x.high * y.high, operator.mul),
            '/': (x.low // max(y.high, 1), x.high // max(y.low, 1), operator.floordiv),
            '%': (0, min(x.high, y.high - 1), operator.mod),
            '&': (0, min(x.high, y.high), operator.and_),
            '|': (0, 2**max(x.high, y.high).bit_length() - 1, operator.or_),
            '^': (0, 2**max(x.high, y.high).bit_length() - 1, operator.xor),
            '<<': (x.low << min(y.low, 15), x.high << min(y.high, 15), operator.lshift),
            '>>': (x.low >> min(y.high, 31), x.high >> min(y.low, 31), operator.rshift),
        }[kind]
        return Node(f'({x.text} {kind} {y.text})', lambda env: value(x.value(env), y.value(env)), low, high)

    def branch(self, scope, depth):
        """`if` as a value. The model copies the variables, so that nothing
        leaves an arm."""
        text, value, low, high = self.decide(scope, depth, self.give)
        return Node(f'({text})', value, low, high)

    def decide(self, scope, depth, end):
        op = self.rng.choice(sorted(COMPARE))
        x, y = self.expr(scope, depth - 1), self.expr(scope, max(depth - 2, 0))
        if x.text.isdigit():
            x = self.variable(scope)
        writes = end != self.give
        yes_text, yes, low, high = self.block(scope.arm(writes), depth - 1, end)
        if depth > 1 and self.rng.random() < 0.3:
            no_text, no, low2, high2 = self.decide(scope, depth - 1, end)
        else:
            no_text, no, low2, high2 = self.block(scope.arm(writes), depth - 1, end)
            no_text = f'{{ {no_text} }}'

        def value(env):
            env = {k: list(v) if isinstance(v, list) else v for k, v in env.items()}
            return (yes if COMPARE[op](x.value(env), y.value(env)) else no)(env)
        return f'if {x.text} {op} {y.text} {{ {yes_text} }} else {no_text}', value, min(low, low2), max(high, high2)

    def give(self, scope, depth):
        e = self.expr(scope, depth)
        if e.text.isdigit():
            e = self.variable(scope)
        return e.text, e.value, e.low, e.high

    def leave(self, scope, depth):
        """The end of a function: `return e;`, `return if ...;`, or an `if` whose
        arms end this way."""
        if depth == 0 or self.rng.random() < 0.4:
            text, value, low, high = self.give(scope, depth)
            return f'return {text};', value, low, high
        if self.rng.random() < 0.5:
            text, value, low, high = self.decide(scope, depth, self.give)
            return f'return {text};', value, low, high
        return self.decide(scope, depth, self.leave)

    def block(self, scope, depth, end):
        """Statements and an end. The value of a block runs them on `env`."""
        texts, steps = [], []
        for _ in range(self.rng.choice([0, 0, 1, 1, 2])):
            kind = self.rng.random()
            e = self.expr(scope, depth)
            if kind < 0.25 and e.text.isdigit():
                e = self.variable(scope)
            if kind < 0.25:
                name, n = scope.free(self.rng), self.rng.randint(1, 3)
                texts.append(f'let mut {name}: Buffer<u32> = buffer_filled({n}, {e.text});')
                steps.append(lambda env, name=name, n=n, e=e: env.__setitem__(name, [e.value(env)] * n))
                scope.buffers[name] = [(e.low, e.high)] * n
                scope.own.add(name)
            elif kind < 0.6 and scope.own:
                name = self.rng.choice(sorted(scope.own))
                i = self.rng.randrange(len(scope.buffers[name]))
                texts.append(f'buffer_set({name}, {i}, {e.text});')
                steps.append(lambda env, name=name, i=i, e=e: env[name].__setitem__(i, e.value(env)))
                slots = scope.buffers[name] = list(scope.buffers[name])
                slots[i] = (e.low, e.high)
            else:
                name = scope.free(self.rng)
                texts.append(f'let {name}: u32 = {e.text};')
                steps.append(lambda env, name=name, e=e: env.__setitem__(name, e.value(env)))
                scope.scalars[name] = (e.low, e.high)
        text, value, low, high = end(scope, depth)

        def run(env):
            for step in steps:
                step(env)
            return value(env)
        return ' '.join(texts + [text]), run, low, high

    def function(self, name, params, depth):
        """A function, sometimes with a closure that may be called `min`."""
        scope = Scope({p: (0, MAX) for p in params})
        first = ''
        closed = None
        if self.rng.random() < 0.5:
            called = self.rng.choice(['min', 'near'])
            text, closed, low, high = self.block(Scope({**scope.scalars, 'u': (0, MAX), 'v': (0, MAX)}), 2, self.leave)
            first = f'    let {called} = |u: u32, v: u32| -> u32 {{ {text} }};\n'
            scope.closure = (called, lambda env, u, v: env['closure'](u, v), low, high)
        text, body, low, high = self.block(scope, depth, self.leave)

        def value(*inputs):
            env = dict(zip(params, inputs))
            captured = dict(env)
            env['closure'] = lambda u, v: closed({**captured, 'u': u, 'v': v})
            return body(env)
        source = f'fn {name}({", ".join(f"{p}: u32" for p in params)}) -> u32 {{\n{first}    {text}\n}}\n'
        return source, value, low, high


def program(seed):
    maker = Maker(random.Random(seed))
    source = ''
    for i in range(2):
        text, value, low, high = maker.function(f'h{i}', ['a', 'b'], 2)
        source += text
        maker.functions.append((f'h{i}', lambda env, a, b, value=value: value(a, b), low, high))
    text, value, _, _ = maker.function('f', ['x'], 4)
    return source + text, value


def run(*cmd, data=b''):
    p = subprocess.run(cmd, input=data, capture_output=True, timeout=60)
    return p.stdout if p.returncode == 0 else f'status {p.returncode}: {p.stderr.decode()}'


def compare(directory, i):
    """The first difference in program `i`, or None, and how it is lowered."""
    seed = f'{args.seed}:{i}'
    source, model = program(seed)
    rng = random.Random(seed)
    inputs = [0, 1, 2, 7, 8, 9, 100, 255, 256, 65535, 65536, 2**31, MAX - 1, MAX] + [rng.getrandbits(32) for _ in range(18)]
    want = [model(x) for x in inputs]
    path = Path(directory) / f'{i}.snru'
    path.write_text(source)
    compute = [compiler, 'compute', path, '--map', 'f']
    text = run(*compute, '--explain')
    if isinstance(text, str):
        return f'{source}\nrefused: {text}', []
    record = json.loads(text)
    check(record)
    got = {'replay': [evaluate(record, x) for x in inputs]}
    for x, w in rng.sample(list(zip(inputs, want)), 4):
        got[f'--eval {x}'] = want if run(*compute, '--eval', str(x)) == f'{w}\n'.encode() else 'another value'
    for backend in ['serial', 'cpu', *['metal'] * args.metal, *['cuda'] * args.cuda] if i % 10 == 0 else []:
        exe = path.with_suffix('.exe')
        built = run(*compute, '--backend', backend, '--workers', '2', '--grain', '8', '-o', exe)
        out = built if isinstance(built, str) else run(exe, data=array('I', inputs).tobytes())
        got[backend] = out if isinstance(out, str) else list(array('I', out))
    path.write_text(source + '\nfn main() {\n' + ''.join(f'println(f({x}));\n' for x in inputs) + '}\n')
    out = run(compiler, 'run', path, '--interp')
    got['interpreter'] = out if isinstance(out, str) else list(map(int, out.split()))
    wrong = [f'{how}: {values}' for how, values in got.items() if values != want]
    return '\n'.join([source, f'inputs: {inputs}', f'model: {want}', *wrong]) if wrong else None, [n['op'] for n in record['values']]


with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(8) as pool:
    ops = set()
    for i, (wrong, used) in enumerate(pool.map(lambda i: compare(tmp, i), range(args.runs))):
        if wrong:
            sys.exit(f'program {i} of seed {args.seed}:\n{wrong}')
        ops.update(used)
    if args.runs >= 80:
        assert ops >= {'min', 'max', 'select_lt', '+', '-', '*', '/', '%', '&', '|', '^', '<<', '>>'}, ops
print(f'{args.runs} random maps agree with the model')
