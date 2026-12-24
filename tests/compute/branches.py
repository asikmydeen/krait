"""`if` as a value, min, max and all comparisons in maps, and every refusal.

Each map runs through --eval, the replay of its certificate, the interpreter and
built programs, and has to agree with a reference written in Python."""
from array import array
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import random
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(root / 'tools'))
from check_compute import check, evaluate

compiler = Path(sys.argv[1]).resolve()
backends = ['serial', 'cpu'] + [b for b in ('metal', 'cuda') if '--' + b in sys.argv]
MAX = 2**32 - 1
rng = random.Random(23)
edges = [0, 1, 2, 7, 8, 9, 10, 15, 254, 255, 256, 257, 770, 2313, 65280, 65281, 2**31 - 1, 2**31, MAX - 1, MAX]
samples = edges + [rng.getrandbits(32) for _ in range(40)]


def run(*cmd, data=b''):
    p = subprocess.run(cmd, input=data, capture_output=True, timeout=60)
    assert p.returncode == 0, (cmd, p.stderr.decode())
    return p.stdout


def agree(directory, source, name, reference, inputs):
    """All ways to run the map `name` give what `reference` gives."""
    path = Path(directory) / f'{name}.kr'
    path.write_text(source)
    compute = [compiler, 'compute', path, '--map', name]
    pairs = isinstance(inputs[0], tuple)
    if pairs:
        compute += ['--op', 'zip']
    inputs = [v if pairs else (v,) for v in inputs]
    want = [reference(*v) for v in inputs]
    record = json.loads(run(*compute, '--explain'))
    check(record)
    assert [evaluate(record, *v) for v in inputs] == want, (name, 'replay')
    for v, w in list(zip(inputs, want))[:20]:
        right = ['--right', str(v[1])] if pairs else []
        assert int(run(*compute, '--eval', str(v[0]), *right)) == w, (name, v)
    calls = ''.join(f'println({name}({", ".join(map(str, v))}));\n' for v in inputs)
    for backend in backends:
        exe = path.with_suffix('.exe')
        run(*compute, '--backend', backend, '--grain', '16', '-o', exe)
        data = array('I', [n for v in inputs for n in v]).tobytes()
        assert run(exe, data=data) == array('I', want).tobytes(), (name, backend)
    path.write_text(source + '\nfn main() {\n' + calls + '}\n')
    assert list(map(int, run(compiler, 'run', path, '--interp').split())) == want, (name, 'interpreter')
    for x, w in known.get(name, []):
        assert reference(x) == w and evaluate(record, x) == w and int(run(*compute, '--eval', str(x))) == w, (name, x)


def order(x):
    return int.from_bytes(bytes(sorted(x.to_bytes(4, 'little'))), 'little')


def f(x):
    low, high = sorted((x % 256, x // 256 % 256))
    return low if low == high else (max(low, 7) + 1) * 2 + high


FIRST = '''
fn f(x: u32) -> u32 {
    let a: u32 = x & 255;
    let b: u32 = (x >> 8) & 255;
    let lo: u32 = min(a, b);
    let hi: u32 = if a < b { b } else { a };
    return if lo == hi { lo } else { (max(lo, 7) + 1) * 2 + hi };
}
fn g(x: u32) -> u32 { return min(x, 255) + 1; }
'''

COMPARE = {'<': lambda a, b: a < b, '<=': lambda a, b: a <= b, '>': lambda a, b: a > b,
           '>=': lambda a, b: a >= b, '==': lambda a, b: a == b, '!=': lambda a, b: a != b}
PAIRS = [(a, b) for a in (0, 1, 7, 2**31, MAX - 1, MAX) for b in (0, 1, 7, 2**31, MAX - 1, MAX)]


def mix(values):
    r = 5
    for v in values:
        r = (r % 65536) * 31 ^ v
    return r


def comparisons():
    """Every comparison as a value and as a statement, with unrelated arms and
    with its operands as the arms, both ways round."""
    source = 'fn mix(r: u32, v: u32) -> u32 { return ((r & 65535) * 31) ^ v; }\n'
    lines = []
    for i, op in enumerate(COMPARE):
        source += f'fn s{i}(a: u32, b: u32) -> u32 {{ if a {op} b {{ return 3; }} else {{ return 5; }} }}\n'
        for arms in ('{ 3 } else { 5 }', '{ a } else { b }', '{ b } else { a }'):
            lines.append(f'let v: u32 = if a {op} b {arms};')
        lines.append(f'let v: u32 = s{i}(a, b);')
    body = ''.join(f'    {line.replace(" v:", f" v{i}:")}\n    let r{i + 1}: u32 = mix(r{i}, v{i});\n'
                   for i, line in enumerate(lines))
    source += f'fn all(a: u32, b: u32) -> u32 {{\n    let r0: u32 = 5;\n{body}    return r{len(lines)};\n}}\n'

    def reference(a, b):
        return mix(v for holds in COMPARE.values() for yes in [holds(a, b)]
                   for v in ((3, 5)[not yes], (a, b)[not yes], (b, a)[not yes], (3, 5)[not yes]))
    return source, reference


# Bounds an arm or an operand needs, in the four spellings of min and of max.
TIGHT = '''
fn low(x: u32) -> u32 {
    let a: u32 = (if x < 255 { x } else { 255 }) + 1;
    let b: u32 = (if x <= 255 { x } else { 255 }) + 1;
    let c: u32 = (if x > 255 { 255 } else { x }) + 1;
    let d: u32 = (if x >= 255 { 255 } else { x }) + 1;
    return a + b * 2 + c * 4 + d * 8;
}
fn high(x: u32) -> u32 {
    let a: u32 = (if x < 9 { 9 } else { x }) - 9;
    let b: u32 = (if x <= 9 { 9 } else { x }) - 9;
    let c: u32 = (if x > 9 { x } else { 9 }) - 9;
    let d: u32 = (if x >= 9 { x } else { 9 }) - 9;
    return (a ^ b) | (c ^ d) | (max(x, 1) - 1) / max(x & 3, 1);
}
fn same(x: u32) -> u32 {
    let a: u32 = if x == 7 { x } else { 7 };
    let b: u32 = if x != 7 { x } else { 7 };
    let c: u32 = if x == 7 { 7 } else { x };
    let d: u32 = if x != 7 { 7 } else { x };
    let e: u32 = if 5 < 5 { 5 } else { 5 };
    return a ^ b ^ (c >> 1) ^ (d << 3) ^ e;
}
'''

VALUES = '''mod std;
fn step(v: u32) -> u32 {
    if v < 100 { v + 1 } else if v == 100 { 7 } else { 100 }
}
fn nested(x: u32) -> u32 {
    let a: u32 = if x < 9 {
        if x < 3 { 1 } else if x == 4 { 40 } else { min(x, 6) }
    } else if x > 200 {
        let t: u32 = x & 63;
        let square = |n: u32| -> u32 { return n * n; };
        square(t)
    } else {
        let t: u32 = { let u: u32 = x >> 1; u ^ 3 };
        t
    };
    let t: u32 = { a & 4095 };
    let c: u32 = if (if t < 50 { 50 } else { t }) != 50 { step(if t >= 60 { t } else { 1 }) } else { 2 };
    return if c <= 7 { (if x > 5 { 10 } else { 20 }) + t } else { { let v: u32 = c; v } };
}
fn closures(x: u32) -> u32 {
    let k: u32 = x & 15;
    let clip = |v: u32| -> u32 {
        let w: u32 = if v < k { floor3(k) } else { v };
        return if w > 99 { 99 } else { w };
    };
    let a: u32 = if x >= 50 { clip(x) } else { clip(3) + clip(x) };
    return a;
}
fn floor3(k: u32) -> u32 { if k == 3 { return 30; } else { return k; } }
fn inside(x: u32) -> u32 {
    let eleven: u32 = 11;
    let mut out: Buffer<u32> = buffer_filled(2, 11);
    let a: u32 = if x < 9 {
        let mut b: Buffer<u32> = buffer_filled(2, x & 7);
        buffer_set(b, 1, buffer_get(out, 0));
        let more: u32 = if x == 5 {
            let mut c: Buffer<u32> = buffer_filled(1, eleven + 79);
            buffer_set(c, 0, buffer_get(c, 0) + buffer_get(b, 1));
            buffer_get(c, 0)
        } else { 1 };
        buffer_set(b, 0, buffer_get(b, 0) + more);
        buffer_get(b, 0) * 100 + buffer_get(b, 1)
    } else {
        let mut v = std::vec::new<u32>(2, x);
        v.push(5);
        v.push(x & 1023);
        (v[0] * 2) ^ v[1]
    };
    buffer_set(out, 1, a);
    return buffer_get(out, 0) * 3 + buffer_get(out, 1);
}
fn arms(x: u32) -> u32 {
    let mut b: Buffer<u32> = buffer_filled(2, x as u32);
    buffer_set(b, 1, 5 as u32);
    if x > 9 {
        buffer_set(b, 0, 1);
        if buffer_get(b, 1) <= (x & 7) {
            buffer_set(b, 1, 80);
            return buffer_get(b, 0) + buffer_get(b, 1);
        } else {
            return buffer_get(b, 0) * 1000 + buffer_get(b, 1);
        }
    } else {
        buffer_set(b, 1, 7);
        return buffer_get(b, 0) ^ buffer_get(b, 1);
    }
}
fn late(x: u32) -> u32 {
    let mut b: Buffer<u32> = buffer_filled(1, x);
    return if x >= 9 {
        buffer_set(b, 0, 6);
        buffer_get(b, 0)
    } else if x == 4 {
        return 44;
    } else {
        buffer_get(b, 0) ^ 1
    };
}
'''


def step(v):
    return v + 1 if v < 100 else 7 if v == 100 else 100


def nested(x):
    if x < 9:
        a = 1 if x < 3 else 40 if x == 4 else min(x, 6)
    else:
        a = (x % 64)**2 if x > 200 else x // 2 ^ 3
    t = a % 4096
    c = step(t if t >= 60 else 1) if max(t, 50) != 50 else 2
    return (10 if x > 5 else 20) + t if c <= 7 else c


def closures(x):
    k = x % 16

    def clip(v):
        return min(99, v if v >= k else 30 if k == 3 else k)
    return clip(x) if x >= 50 else clip(3) + clip(x)


def inside(x):
    a = (x % 8 + (101 if x == 5 else 1)) * 100 + 11 if x < 9 else 10 ^ x % 1024
    return 33 + a


def arms(x):
    if x > 9:
        return 81 if 5 <= x % 8 else 1005
    return x ^ 7


# The builtin stands behind the closures and functions of the program.
OWN = '''mod helper;
fn min(a: u32, b: u32) -> u32 { return a ^ b; }
fn own(x: u32) -> u32 { return min(x, 255) | (max(x & 15, 3) << 8); }
fn closure(x: u32) -> u32 {
    let min = |a: u32, b: u32| -> u32 { return a & b; };
    return min(x, 255) + own(x & 7) + helper::least(x);
}
'''
MODULE = 'fn least(x: u32) -> u32 { return min(x, 5); }\n'
CLOSURE = '''fn outer(x: u32) -> u32 {
    let min = |a: u32, b: u32| -> u32 { return min(a, b) & 3; };
    return min(x, 9) + below(x) * 8;
}
fn below(x: u32) -> u32 { return min(x, 9); }
fn bound(x: u32) -> u32 {
    let min: u32 = min(x, 255);
    return min + 1;
}
'''


def own(x):
    return x ^ 255 | max(x % 16, 3) * 256


accepted = [
    ((root / 'examples/compute/order.kr').read_text(), {'order': order}),
    (FIRST, {'f': f, 'g': lambda x: min(x, 255) + 1}),
    (TIGHT, {'low': lambda x: (min(x, 255) + 1) * 15,
             'high': lambda x: (max(x, 1) - 1) // max(x % 4, 1),
             'same': lambda x: 7 ^ x ^ x // 2 ^ 56 ^ 5}),
    (VALUES, {'nested': nested, 'closures': closures, 'inside': inside, 'arms': arms,
              'late': lambda x: 6 if x >= 9 else 44 if x == 4 else x ^ 1}),
    (OWN, {'own': own, 'closure': lambda x: x % 256 + own(x % 8) + min(x, 5)}),
    (CLOSURE, {'outer': lambda x: min(x, 9) % 4 + min(x, 9) * 8, 'bound': lambda x: min(x, 255) + 1}),
]
known = {'order': [(0x01FF0280, 4286579201), (7, 117440512), (67305985, 67305985)],
         'f': [(0, 0), (770, 19), (2313, 9), (65281, 271)], 'g': [(4000000000, 256)]}

# Valid programs whose arms write or return. A map must not compute something else.
TRAPS = '''fn h(x: u32) -> u32 {
    let five: u32 = 5;
    let mut buf: Buffer<u32> = buffer_filled(1, five);
    let a: u32 = if x < 9 { buffer_set(buf, 0, 6); 1 } else { 2 };
    return a + buffer_get(buf, 0);
}
fn k(x: u32) -> u32 {
    let a: u32 = if x < 9 { return 3; } else { 2 };
    return a + 10;
}
'''
RETURN = ('`return` in an `if` or block used as a value leaves the whole function; '
          'end the arm with its value, without `return`')


def write(name):
    return (f'an `if` or block used as a value cannot write to `{name}`, which is declared outside it; '
            'give the new element as the value and write it afterwards, or declare the collection inside')


IF = '`let v: u32 = if ... { ... } else { ... };`'
LET = 'write `let a: u32 = ...`'
ASSIGN = 'bind the new value to a new name, such as `let b: u32 = if ... { ... } else { ... };`'
LOOP = 'a map cannot loop; write out the steps, or put one step in a function and call it for each'
MATCH = 'a map cannot use `match` or `if let`; write `if x == 1 { ... } else if x == 2 { ... } else { ... }`'
CAST = 'leave out the cast, and give a literal its type with `let n: u32 = ...`'
CALL = 'call only `min`, `max`, and functions and closures over `u32`'
NOT_U32 = 'this value is not a `u32`; use `u32` values, and a local `Buffer<u32>` for several of them'
OPERANDS = 'bound the operands, such as `x & 255` or `min(x, N)`'
APART = 'bound the operands, such as `max(x, N) - N` or `N - min(x, N)`'
COUNT = 'bound the count, such as `n & 31` or `min(n, 31)`'
ARMS = ', and both arms of an `if` are always evaluated'
ONLY_U32 = 'use `u32` for every parameter and for the result'
BUFFER = 'let mut b: Buffer<u32> = buffer_filled(2, x);\n'
VECTOR = 'let mut v = std::vec::new<u32>(2, x);\n'

# The body of `fn f(x: u32) -> u32` from line 2 on, the line, and the message.
bodies = [
    # Writes and returns in value arms, at any depth.
    (BUFFER + 'let a: u32 = if x < 3 { 1 } else { buffer_set(b, 1, 6); 2 };\nreturn a;', 3, write('b')),
    (BUFFER + 'let a: u32 = { buffer_set(b, 1, 6); 2 };\nreturn a;', 3, write('b')),
    (BUFFER + 'return min(x, 9) + (if x < 3 { buffer_set(b, 1, 6); 1 } else { 2 });', 3, write('b')),
    (BUFFER + 'buffer_set(b, 0, if x < 3 { buffer_set(b, 1, 6); 1 } else { 2 });\nreturn 1;', 3, write('b')),
    (BUFFER + 'if x < 3 {\nlet a: u32 = if x < 2 { buffer_set(b, 1, 6); 1 } else { 2 };\nreturn a; } else { return 1; }',
     4, write('b')),
    (BUFFER + 'return if ({ buffer_set(b, 0, 1); 3 }) < x { 1 } else { 2 };', 3, write('b')),
    (BUFFER + 'let a: u32 = if x < 9 {\nif x < 3 {\nbuffer_set(b, 1, 6); 1 } else { 2 } } else { 3 };\nreturn a;', 5, write('b')),
    ('let a: u32 = if x < 9 {\n' + BUFFER + 'if x < 3 {\nbuffer_set(b, 1, 6); 1 } else { 2 } } else { 3 };\nreturn a;', 5, write('b')),
    ('let a: u32 = if x < 9 {\n' + BUFFER + 'let c: u32 = if x < 3 {\nbuffer_set(b, 1, 6); 1 } else { 2 };\nc } else { 3 };\nreturn a;',
     5, write('b')),
    (VECTOR + 'let a: u32 = if x < 3 { v.push(x); 1 } else { 2 };\nreturn a;', 3, write('v')),
    (VECTOR + 'let a: u32 = if x < 3 { { v.push(x); 1 } } else { 2 };\nreturn a;', 3, write('v')),
    ('let a: u32 = if x < 3 { 1 } else if x < 5 { 2 } else { return 9; };\nreturn a;', 2, RETURN),
    ('let a: u32 = if x < 9 {\nif x < 3 {\nreturn 1; }\n5 } else { 2 };\nreturn a;', 4, RETURN),
    ('let a: u32 = if x < 9 { if x < 3 {\nreturn 1; } else { 5 } } else { 2 };\nreturn a;', 3, RETURN),
    ('let a: u32 = if x < 9 { { let b: u32 = 4;\nreturn b; } } else { 2 };\nreturn a;', 3, RETURN),
    ('let a: u32 = if x < 9 { return if x < 3 { 1 } else { 2 }; } else { 2 };\nreturn a;', 2, RETURN),
    ('let a: u32 = if x < 9 { while x < 3 {\nreturn 1; } 5 } else { 2 };\nreturn a;', 3, RETURN),
    ('let c = |v: u32| -> u32 {\nlet a: u32 = if v < 9 { return 3; } else { 2 };\nreturn a + 10; };\nreturn c(x);', 3, RETURN),
    # Operations that are not total.
    ('return x + 1;', 2, f'`+` may leave `u32`, with operands in 0..={MAX} and 1..=1; {OPERANDS}'),
    ('return (x & 255) * x;', 2, f'`*` may leave `u32`, with operands in 0..=255 and 0..={MAX}; {OPERANDS}'),
    ('return x << 2;', 2, f'`<<` may leave `u32`, with operands in 0..={MAX} and 2..=2; {OPERANDS}'),
    ('return 9 - (x & 15);', 2, f'`-` may leave `u32`, with operands in 9..=9 and 0..=15; {APART}'),
    ('return 9 / x;', 2, f'`/` may divide by 0, with a divisor in 0..={MAX}; bound the divisor, such as `max(d, 1)`'),
    ('return x % (x & 3);', 2, '`%` may divide by 0, with a divisor in 0..=3; bound the divisor, such as `max(d, 1)`'),
    ('return x >> (x & 63);', 2, f'`>>` may shift by more than 31, with a count in 0..=63; {COUNT}'),
    ('return 1 << x;', 2, f'`<<` may shift by more than 31, with a count in 0..={MAX}; {COUNT}'),
    ('return if x > 0 { x - 1 } else { 0 };', 2,
     f'`-` may leave `u32`, with operands in 0..={MAX} and 1..=1{ARMS}; {APART}, inside the arm'),
    ('if x > 0 {\nreturn 9 / x; } else { return 0; }', 3,
     f'`/` may divide by 0, with a divisor in 0..={MAX}{ARMS}; bound the divisor, such as `max(d, 1)`, inside the arm'),
    # The statements a map cannot hold.
    ('let a = x & 255;\nreturn a;', 2, f'`let a` has no type; {LET}'),
    ('let a = if x < 3 { x } else { 3 };\nreturn a;', 2, f'`let a` has no type; {LET}'),
    ('let mut a: u32 = x;\nreturn a;', 2, f'`a` cannot be `mut` in a map; {LET}'),
    ('let mut a: u32 = x;\nif x < 3 {\na = 3; }\nreturn a;', 4, f'a map cannot assign to `a`; {ASSIGN}'),
    ('let mut a = 1;\na += 1;\nreturn x;', 3, f'a map cannot assign to `a`; {ASSIGN}'),
    (BUFFER + 'b = buffer_filled(1, x);\nreturn 1;', 3, f'a map cannot assign to `b`; {ASSIGN}'),
    (VECTOR + 'v.push(x);\nv[0] = 5;\nreturn v[0];', 4,
     'a map cannot assign to an element; use a `Buffer<u32>` and `buffer_set(b, i, value)`'),
    ('let mut a: u32 = 0;\nfor i in 0..3 { a = a + 1; }\nreturn a;', 3, LOOP),
    ('while x < 3 { }\nreturn x;', 2, LOOP),
    ('loop { return x; }', 2, LOOP),
    ('match x { 1 => { return 2; } _ => { return 3; } }', 2, MATCH),
    ('let a: u32 = match x { 1 => 2, _ => 3 };\nreturn a;', 2, MATCH),
    ('if x < 3 { return 1; }\nreturn x;', 2, 'early `return` without an `else` that returns too; '
     'put the rest of the function in the `else`, or write `return if ... { ... } else { ... };`'),
    (BUFFER + 'if x < 3 { buffer_set(b, 0, 1); }\nreturn x;', 3,
     f'`if` without `else`; add an `else` that gives a value: {IF}'),
    (BUFFER + 'if x < 3 { buffer_set(b, 0, 1); } else { buffer_set(b, 0, 2); }\nreturn x;', 3,
     f'an `if` before the end of the map has to give a value; write {IF}'),
    ('if x < 3 { return 1; } else { return 2; }\nreturn 3;', 2, 'what follows this statement never runs; remove it'),
    ('return 1;\nreturn 2;', 2, 'what follows this statement never runs; remove it'),
    ('{ let a: u32 = x; }\nreturn x;', 2,
     'a block that gives no value; write its statements without the `{ }` around them'),
    ('println(x);\nreturn x;', 2, '`println` is called for its effect, and a map has none; remove the call'),
    ('x;\nreturn x;', 2, 'an expression whose value is not used; remove it'),
    ('let (a, b) = (x, x);\nreturn a ^ b;', 2, 'a map has no tuples; bind each value with its own `let a: u32 = ...`'),
    ('let a: u64 = 5;\nreturn x;', 2, f'`a` has type `u64`, but a map computes with `u32`; {LET}'),
    ('let a: bool = x < 3;\nreturn if a { 1 } else { 2 };', 2,
     '`a` has type `bool`, but a map computes with `u32`; write the comparison in the `if` itself'),
    ('let a: [u32; 2] = [x, 6];\nreturn a[0];', 2, '`a` has type `[u32; 2]`, but a map computes with `u32`; '
     'use a `Buffer<u32>` made with `buffer_filled(n, value)`'),
    (BUFFER + 'let c: Buffer<u32> = b;\nreturn x;', 3, '`c` has type `Buffer<u32>`, but a map computes with `u32`; '
     'use `u32` values, and each collection by its first name'),
    ('let a = [x, 6];\nreturn a[0];', 2, NOT_U32),
    # Conditions.
    ('return if x > 3 && x < 9 { 1 } else { 2 };', 2, 'a map cannot use `&&` in a condition; '
     'nest two: `if a { if b { yes } else { no } } else { no }`'),
    ('if x > 3 || x < 9 { return 1; } else { return 2; }', 2, 'a map cannot use `||` in a condition; '
     'use `else if`: `if a { yes } else if b { yes } else { no }`'),
    ('return if !(x < 9) { 1 } else { 2 };', 2, 'a map cannot use `!` in a condition; '
     'turn the comparison around, such as `a >= b` for `!(a < b)`'),
    ('return if true { 1 } else { 2 };', 2, 'the condition is always the same; keep only the arm that runs'),
    ('return if small(x) { 1 } else { 2 };', 2, 'the condition is not a comparison; compare two `u32` values, such as `f(x) == 1`'),
    ('return if (x < 3) == (x < 5) { 1 } else { 2 };', 2, 'a condition is not a `u32`; give numbers: `if a < b { 1 } else { 0 }`'),
    # Expressions.
    ('return (x as u64) as u32;', 2, f'a map cannot cast to `u64`; {CAST}'),
    ('return if (x as u8) < 3 { 1 } else { 2 };', 2, f'a map cannot cast to `u8`; {CAST}'),
    ('return if (x as u8) + 1 < 3 { 1 } else { 2 };', 2, 'a map cannot compute in `u8`; use `u32`'),
    ('return if -1 < 3 { 1 } else { 2 };', 2, 'a map has no negative numbers; use `u32` values, and subtract with `a - b`'),
    ('return if 1.5 < 2.5 { 1 } else { 2 };', 2, NOT_U32),
    ('return if 5000000000 < 3 { 1 } else { 2 };', 2, '`5000000000` does not fit `u32`; use a literal in 0..=4294967295'),
    ('return if 18446744073709551615 < 3 { 1 } else { 2 };', 2,
     '`18446744073709551615` does not fit `u32`; use a literal in 0..=4294967295'),
    ('return min(x, LIMIT);', 2, '`LIMIT` is not a `u32` of this map; use a parameter, a local `u32` or a literal'),
    ('return (|v: u32| -> u32 { return v; })(x);', 2, 'a map cannot use a closure without a name; '
     'bind it with `let f = |v: u32| -> u32 { ... };` and call `f`'),
    # Calls.
    ('return abs(x);', 2, f'a map cannot call `abs`; {CALL}'),
    ('return foreign(x);', 2, 'a map cannot call the extern function `foreign`; call a Krait function over `u32`'),
    ('return wide(x, 5);', 2, f'`wide` takes or returns another type than `u32`; {ONLY_U32}'),
    ('return bounded(x & 3);', 2, '`bounded` has a contract; use a function without `requires` and `ensures`'),
    ('if x < 3 { return x; } else { return f(x / 2); }', 2, '`f` calls itself; '
     'write it as `if n <= K { return n & M; } return f(n / A) + f(n / B);` or without recursion'),
    # Local storage.
    ('let x: u32 = 5;\nreturn x;', 2, '`x` is declared twice; give the second one another name'),
    ('let a: u32 = if x < 3 {\nlet x: u32 = 5; x } else { 1 };\nreturn a;', 3, '`x` is declared twice; give the second one another name'),
    ('let mut a = |v: u32| -> u32 { return v; };\nreturn a(x);', 2, 'closure `a` cannot be `mut`; write `let a = ...`'),
    ('let a = |v: u64| -> u32 { return 1; };\nreturn a(5);', 2, f'closure `a` takes or returns another type than `u32`; {ONLY_U32}'),
    (BUFFER + 'let a = |v: u32| -> u32 { return v; };\nreturn a(x);', 3,
     'closure `a` follows another closure or a local collection; declare it before them, or make it a function'),
    ('let mut b = buffer_filled(2, x);\nreturn 1;', 2, '`b` has no type `Buffer<u32>`; write `let mut b: Buffer<u32> = ...`'),
    ('let mut b: Buffer<u32> = buffer_filled(257, x);\nreturn 1;', 2, 'the size has to be a literal in 0..=256; write the number'),
    (BUFFER + 'return buffer_get(b, (x & 1) as i64);', 3,
     'the index has to be a literal in 0..=256; write the number, and choose between elements with `if`'),
    (BUFFER + 'return buffer_get(b, 2);', 3, 'element 2 is past the end of `b`, which holds 2 here; create it with more elements'),
    (BUFFER + 'buffer_set(b, 2, x);\nreturn 1;', 3, 'element 2 is past the end of `b`, which holds 2 here; create it with more elements'),
    (VECTOR + 'return v[0];', 3, 'element 0 is past the end of `v`, which holds 0 here; `push` the element first'),
    (VECTOR + 'v.push(x);\n' * 257 + 'return 1;', 259, '`v` would hold more than 256 elements; push fewer'),
    (VECTOR + 'return buffer_get(v.buf, 0);', 3,
     'this is not the name of a local `Buffer<u32>`; create it in this function with `buffer_filled(n, value)`'),
    (VECTOR + 'v.push(x);\nv.pop();\nreturn 1;', 4, 'a map cannot call the method `pop`; use only `push` and `v[i]` on a local vector'),
    (VECTOR + 'return v.get(0);', 3, 'a map cannot call the method `get`; read a local vector with `v[i]`, where `i` is a literal'),
    ('let mut v = std::vec::empty<u32>();\nreturn 1;', 2, 'a map cannot create a collection with `std::vec::empty<u32>`; '
     'write `let mut b: Buffer<u32> = buffer_filled(n, value)`'),
]
HELPERS = '''mod std;
fn small(x: u32) -> bool { return x < 3; }
extern fn foreign(x: u32) -> u32;
fn wide(x: u32, k: u64) -> u32 { return x; }
fn bounded(x: u32) -> u32 requires { x < 5 } { return x; }
const LIMIT: u32 = 5;
'''


def chain(n, body):
    """`f` calls `c1` on line 2, which calls `c2` on line 3, and so on."""
    calls = ''.join(f'fn c{i}(x: u32) -> u32 {{ return {body.replace("next", f"c{i + 1}")}; }}\n' for i in range(1, n))
    return f'fn f(x: u32) -> u32 {{ return c1(x); }}\n{calls}fn c{n}(x: u32) -> u32 {{ return x; }}\n'


# Whole programs that are refused on line 1, and the flags for them.
programs = [
    ('fn f(x: u32, y: u32) -> u32 { return x; }', [], '`f` takes 2 instead of 1 parameters; '
     'give it one parameter, or two as the first function of `--op zip`'),
    ('fn f(x: u32) -> u32 { return x; }', ['--op', 'zip', '--right', '1'], '`f` takes 1 instead of 2 parameters; '
     'give it two parameters, or leave out `--op zip`'),
    ('fn f(x: u64) -> u32 { return 1; }', [], f'`f` takes or returns another type than `u32`; {ONLY_U32}'),
    ('fn f(x: u32) { println(x); }', [], f'`f` takes or returns another type than `u32`; {ONLY_U32}'),
    ('fn f(x: u32) -> u32 ensures { result == x } { return x; }', [],
     '`f` has a contract; use a function without `requires` and `ensures`'),
]


def refused(path, name, message, *flags):
    p = subprocess.run([compiler, 'compute', path, '--map', name, '--eval', '1', *flags], capture_output=True, timeout=60)
    assert p.returncode == 1 and not p.stdout, (path.read_text(), p)
    assert p.stderr.decode() == f'compute: {name}: {message}\n', (path.read_text(), message, p.stderr.decode())
    # The style of all messages: the fix comes after `; `, without a full stop.
    assert '; ' in message and message[-1] != '.' and message.count('`') % 2 == 0, message


with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / 'map.kr'
    (Path(tmp) / 'helper.kr').write_text(MODULE)
    source, reference = comparisons()
    cases = [(source, name, of, samples) for source, maps in accepted for name, of in maps.items()]
    cases.append((source, 'all', reference, PAIRS))
    cases.append((OWN, 'min', lambda a, b: a ^ b, PAIRS))
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(lambda case: agree(tmp, *case), cases))
    print('values of if, min, max and comparisons agree on', ', '.join(backends))

    # The operands and arms of `==` are written out once.
    path.write_text('fn f(x: u32) -> u32 { return if (x & 7) == (x >> 3) { x ^ 1 } else { x | 1 }; }')
    record = json.loads(run(compiler, 'compute', path, '--map', 'f', '--explain'))
    assert sorted(n['op'] for n in record['values']) == sorted(
        ['input', *['const'] * 4, '&', '>>', '^', '|', 'select_lt', 'select_lt'])

    path.write_text(TRAPS + 'fn main() { println(h(1)); println(h(10)); println(k(1)); println(k(10)); }')
    assert run(compiler, 'run', path, '--interp').split() == [b'7', b'7', b'3', b'12']
    refused(path, 'h', 'line 4: ' + write('buf'))
    refused(path, 'k', 'line 8: ' + RETURN)
    for body, line, message in bodies:
        path.write_text(f'fn f(x: u32) -> u32 {{\n{body}\n}}\n{HELPERS}')
        refused(path, 'f', f'line {line}: {message}')
    for source, flags, message in programs:
        path.write_text(source)
        refused(path, 'f', 'line 1: ' + message, *flags)
    path.write_text('fn f(x: u32) -> u32 {\nreturn if x < 3 { 1 };\n}\n')
    p = subprocess.run([compiler, 'compute', path, '--map', 'f', '--eval', '1'], capture_output=True, timeout=60)
    assert p.returncode == 1 and b':2:8: an `if` used as a value needs an `else`; add `else { ... }`' in p.stderr, p.stderr
    # A number for --eval can be hexadecimal.
    path.write_text('fn f(x: u32) -> u32 { return x >> 4; }')
    assert run(compiler, 'compute', path, '--map', 'f', '--eval', '0xFFFFFFFF').split() == [b'268435455']
    for text in ('0x1FFFFFFFF', '4294967296', '0x', 'ten'):
        p = subprocess.run([compiler, 'compute', path, '--map', 'f', '--eval', text], capture_output=True, timeout=60)
        want = f'compute: `--eval` needs a number in 0..={MAX}, such as `255` or `0xFF`, not `{text}`\n'
        assert (p.returncode, p.stderr.decode()) == (1, want), p.stderr
    path.write_text(chain(32, 'next(x)'))
    refused(path, 'f', 'line 32: the call of `c32` is inside 32 other calls; merge some of these functions')
    path.write_text(chain(14, 'next(x) ^ next(x)'))
    refused(path, 'f', 'line 12: the map expands to more than 16384 operations; '
            'call fewer functions, since each call is written out')
    # A line in another module names its file.
    (Path(tmp) / 'helper.kr').write_text('\nfn next(x: u32) -> u32 { return x + 1; }\n')
    path.write_text('mod helper;\nfn f(x: u32) -> u32 { return helper::next(x); }\n')
    refused(path, 'f', f'line 2 of {Path(tmp) / "helper.kr"}: `+` may leave `u32`, with operands in 0..={MAX} and 1..=1; {OPERANDS}')
    # A changed copy of std::vec is not the one the map core knows.
    (Path(tmp) / 'std').mkdir()
    for file in (root / 'std').iterdir():
        (Path(tmp) / 'std' / file.name).write_text(file.read_text() + ('\n' if file.name == 'vec.kr' else ''))
    path.write_text('mod std;\nfn f(x: u32) -> u32 {\n' + VECTOR + 'return 1;\n}\n')
    refused(path, 'f', 'line 3: a map needs the `std::vec` that comes with the compiler; '
            'remove your copy, or use a `Buffer<u32>`')
print(len(bodies) + len(programs) + 7, 'refusals name the line and the fix')
