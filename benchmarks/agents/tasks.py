"""The tasks of the trial: what is asked, and hidden tests made by Python.

Nothing here is shown to the models except `ask`, the examples and the starting code.
"""
import os
import random
import struct
import subprocess
from collections import Counter, OrderedDict

LOW, HIGH = -2**63, 2**63 - 1


def intervals(text):
    rows = sorted(tuple(map(int, l.split())) for l in text.splitlines()[1:])
    out = []
    for a, b in rows:
        if out and a <= out[-1][1] + 1:
            out[-1][1] = max(out[-1][1], b)
        else:
            out.append([a, b])
    return ''.join(f'{a} {b}\n' for a, b in out)


def intervals_cases(r):
    yield '3\n1 3\n8 9\n4 5\n'
    yield '4\n5 5\n1 2\n2 7\n10 12\n'
    yield '1\n0 0\n'
    yield f'2\n5 {HIGH}\n1 3\n'
    yield f'3\n{HIGH} {HIGH}\n{LOW} {LOW}\n0 {HIGH}\n'
    yield f'3\n{LOW} {HIGH}\n3 4\n{HIGH - 1} {HIGH}\n'
    yield f'2\n{LOW} -5\n-4 {HIGH}\n'
    for _ in range(12):
        n = r.choice([2, 5, 30, 2000])
        rows = []
        for _ in range(n):
            a = r.randrange(-10 * n, 10 * n)
            rows.append(f'{a} {a + r.randrange(0, 12)}\n')
        yield f'{n}\n' + ''.join(rows)


def topwords(text):
    head, _, body = text.partition('\n')
    words = ''.join(c if c.isascii() and c.isalpha() else ' ' for c in body).lower().split()
    best = sorted(Counter(words).items(), key=lambda p: (-p[1], p[0]))[:int(head)]
    return ''.join(f'{w} {n}\n' for w, n in best)


def topwords_cases(r):
    yield '2\nThe cat and the dog.\nA cat!\n'
    yield "3\nIt's its IT. Cafe99bar\n"
    yield '5\n\n'
    yield '1\n123 456 !!\n'
    yield '4\nna\u00efve caf\u00e9 na ve\n'
    yield '10\nz y x w v u\n'
    for _ in range(10):
        pool = [''.join(r.choice('abcDEF') for _ in range(r.randrange(1, 4))) for _ in range(60)]
        yield f'{r.randrange(1, 80)}\n' + ''.join(
            r.choice(pool) + r.choice([' ', ', ', '\n', '-', '3', '\t'])
            for _ in range(r.choice([10, 300, 40000]))) + '\n'


def calc(text):
    def fits(v):
        assert LOW <= v <= HIGH
        return v

    def run(s):
        at = 0

        def peek():
            nonlocal at
            while at < len(s) and s[at] == ' ':
                at += 1
            return s[at] if at < len(s) else ''

        def total():
            nonlocal at
            v = product()
            while peek() in ('+', '-'):
                op = s[at]
                at += 1
                w = product()
                v = fits(v + w if op == '+' else v - w)
            return v

        def product():
            nonlocal at
            v = atom()
            while peek() in ('*', '/'):
                op = s[at]
                at += 1
                w = atom()
                if op == '*':
                    v = fits(v * w)
                else:
                    if w == 0:
                        raise ValueError
                    v = abs(v) // abs(w) * (1 if (v < 0) == (w < 0) else -1)
            return v

        def atom():
            nonlocal at
            c = peek()
            if c == '-':
                at += 1
                return -atom()
            if c == '(':
                at += 1
                v = total()
                if peek() != ')':
                    raise ValueError
                at += 1
                return v
            if not c.isdigit():
                raise ValueError
            start = at
            while at < len(s) and s[at].isdigit():
                at += 1
            return int(s[start:at])
        v = total()
        if peek():
            raise ValueError
        return v
    out = []
    for line in text.splitlines():
        try:
            out.append(str(run(line)))
        except ValueError:
            out.append('error')
    return '\n'.join(out) + '\n'


def calc_cases(r):
    yield '1 + 2 * 3\n8 - 3 - 2\n(1 + 2\n'
    yield '-2 + 5\n100 / 10 / 5\n7 / 0\n'
    yield '2 * -3\n- - 4\n-(2 + 3) * 2\n-7 / 2\n7 / -2\n'
    yield '1 2\n1 +\n)\n()\n4 )\n*3\n1 + 2 x\n'
    yield '5 / (3 - 3)\n(((9)))\n((1)\n0 / 5\n'

    def make(d):
        if d == 0 or r.random() < .2:
            return str(r.randrange(0, 50))
        k = r.random()
        if k < .15:
            return '-' + make(d - 1)
        if k < .35:
            return '(' + make(d - 1) + ')'
        return make(d - 1) + r.choice(['+', ' - ', '-', '*', ' / ', ' + ']) + make(d - 1)
    for _ in range(12):
        rows = []
        while len(rows) < 40:
            line = make(r.randrange(1, 5))
            if r.random() < .15:
                k = r.randrange(len(line))
                line = line[:k] + r.choice('()+x ') + line[k:]
            try:
                calc(line)
            except AssertionError:                                   # the task promises that values fit
                continue
            rows.append(line)
        yield '\n'.join(rows) + '\n'


def runs(text):
    out = []
    for line in text.splitlines():
        s, i = '', 0
        while i < len(line):
            n = 1
            while n < 9 and i + n < len(line) and line[i + n] == line[i]:
                n += 1
            s += f'{n}{line[i]}'
            i += n
        out.append(s)
    return '\n'.join(out) + '\n'


def runs_cases(r):
    yield 'aaab\nzz\n'
    yield 'x\naaaaaaaaaaaa\n'
    for n in (8, 9, 10, 17, 18, 19, 27, 28):
        yield 'q' * n + '\n' + 'ab' + 'c' * n + 'd\n'
    for _ in range(8):
        yield ''.join(''.join(r.choice('ab ') * r.randrange(1, 23) for _ in range(r.randrange(1, 9))).strip() + 'e\n'
                      for _ in range(20))


def bank(text):
    have, past, out = {}, {}, []

    def move(name, by):
        have[name] = have.get(name, 0) + by
        past.setdefault(name, []).append(by)
    for line in text.splitlines():
        w = line.split(' ')
        if w[0] == 'deposit' and len(w) == 3:
            move(w[1], int(w[2]))
            out.append('ok')
        elif w[0] == 'withdraw' and len(w) == 3:
            fine = have.get(w[1], 0) >= int(w[2])
            if fine:
                move(w[1], -int(w[2]))
            out.append('ok' if fine else 'refused')
        elif w[0] == 'balance' and len(w) == 2:
            out.append(str(have.get(w[1], 0)))
        elif w[0] == 'transfer' and len(w) == 4:
            fine = have.get(w[1], 0) >= int(w[3])
            if fine:
                move(w[1], -int(w[3]))
                move(w[2], int(w[3]))
            out.append('ok' if fine else 'refused')
        elif w[0] == 'history' and len(w) == 2:
            out += [str(v) for v in past.get(w[1], [])] or ['none']
        else:
            out.append('unknown')
    return '\n'.join(out) + '\n'


def bank_cases(r):
    yield 'deposit ann 10\ntransfer ann bob 4\nbalance ann\nbalance bob\nhistory ann\n'
    yield 'transfer ann bob 1\nhistory bob\ntransfer ann bob\n'
    yield 'deposit a 5\ntransfer a a 5\nhistory a\nbalance a\ntransfer a a 6\nhistory a\n'
    yield 'transfer a b 0\nhistory a\nhistory b\nhistory\nhistory a b\n'
    for _ in range(12):
        rows = []
        for _ in range(r.choice([20, 400])):
            a, b, n = r.choice('pqrs'), r.choice('pqrs'), r.randrange(0, 40)
            rows.append(r.choice([f'deposit {a} {n}', f'withdraw {a} {n}', f'balance {a}',
                                  f'transfer {a} {b} {n}', f'transfer {a} {b} {n}', f'history {a}', 'nonsense']))
        yield '\n'.join(rows) + '\n'


def stock(text):
    items, out = {}, []
    for line in text.splitlines():
        w = line.split(' ')
        if w[0] == 'add':
            count = items.get(w[1], (0, 0))[0]
            items[w[1]] = (count + int(w[2]), int(w[3]))
        elif w[0] == 'list':
            out += [f'{k} x{items[k][0]} @{items[k][1]}' for k in sorted(items)]
        elif w[0] == 'value':
            out.append(str(sum(c * p for c, p in items.values())))
        elif w[0] == 'rename':
            if w[1] not in items:
                out.append('missing')
            elif w[1] != w[2]:
                count, price = items.pop(w[1])
                if w[2] in items:
                    items[w[2]] = (items[w[2]][0] + count, items[w[2]][1])
                else:
                    items[w[2]] = (count, price)
    return ''.join(l + '\n' for l in out)


def stock_cases(r):
    yield 'add nut 2 3\nadd bolt 1 4\nadd nut 1 5\nlist\nvalue\n'
    yield 'add a 1 2\nadd b 3 4\nrename a b\nlist\nrename zed a\n'
    yield 'add a 1 2\nrename a a\nlist\nrename a c\nlist\nvalue\n'
    yield 'add B 1 1\nadd a 1 1\nadd ab 1 1\nadd Z 1 1\nadd 10 1 1\nadd 9 1 1\nlist\n'
    for _ in range(12):
        names = [''.join(r.choice('abX1') for _ in range(r.randrange(1, 4))) for _ in range(12)]
        rows = []
        for _ in range(r.choice([20, 300])):
            a, b = r.choice(names), r.choice(names)
            rows.append(r.choice([f'add {a} {r.randrange(50)} {r.randrange(90)}'] * 3 +
                                 [f'rename {a} {b}'] * 2 + ['list', 'value']))
        yield '\n'.join(rows) + '\nlist\n'


def lru(text):
    lines = text.splitlines()
    size, kept, out = int(lines[0]), OrderedDict(), []
    for line in lines[1:]:
        w = line.split(' ')
        if w[0] == 'put':
            kept[w[1]] = w[2]
            kept.move_to_end(w[1])
            if len(kept) > size:
                kept.popitem(last=False)
        elif w[0] == 'get':
            if w[1] in kept:
                kept.move_to_end(w[1])
            out.append(kept.get(w[1], '-'))
        else:
            out.append(' '.join(reversed(kept)) or 'empty')
    return '\n'.join(out) + '\n'


def lru_cases(r):
    yield '2\nput a one\nput b two\nget a\nput c three\nget b\nkeys\n'
    yield '1\nkeys\nput a x\nput a y\nget a\nput b z\nkeys\n'
    yield '3\nput a 1\nput b 2\nput c 3\nput a 4\nput d 5\nget b\nkeys\n'
    for _ in range(12):
        size = r.choice([1, 2, 5, 200])
        rows = [str(size)]
        for _ in range(r.choice([30, 5000])):
            k = f'k{r.randrange(size * 2 + 1)}'
            rows.append(r.choice([f'put {k} v{r.randrange(1000)}', f'get {k}'] * 6 + ['keys']))
        yield '\n'.join(rows) + '\nkeys\n'


def tree(text):
    root, out = None, []

    def insert(t, x):
        if t is None:
            return [x, None, None]
        node = t
        while node[0] != x:
            side = 1 if x < node[0] else 2
            if node[side] is None:
                node[side] = [x, None, None]
            node = node[side]
        return t

    def delete(t, x):
        if t is None:
            return None
        if x < t[0]:
            t[1] = delete(t[1], x)
        elif x > t[0]:
            t[2] = delete(t[2], x)
        elif t[1] is None:
            return t[2]
        elif t[2] is None:
            return t[1]
        else:
            low = t[2]
            while low[1]:
                low = low[1]
            t[0] = low[0]
            t[2] = delete(t[2], low[0])
        return t

    def walk(t):
        return [] if t is None else [t[0]] + walk(t[1]) + walk(t[2])

    def depth(t):
        return 0 if t is None else 1 + max(depth(t[1]), depth(t[2]))
    for line in text.splitlines():
        w = line.split(' ')
        if w[0] == 'insert':
            root = insert(root, int(w[1]))
        elif w[0] == 'delete':
            root = delete(root, int(w[1]))
        elif w[0] == 'show':
            out.append(' '.join(map(str, walk(root))) or 'empty')
        else:
            out.append(str(depth(root)))
    return '\n'.join(out) + '\n'


def tree_cases(r):
    yield 'insert 5\ninsert 2\ninsert 8\ninsert 7\nshow\ndelete 5\nshow\ndepth\n'
    yield 'show\ndepth\ndelete 4\ninsert 4\ninsert 4\nshow\ndelete 4\nshow\n'
    yield ''.join(f'insert {i}\n' for i in range(300)) + 'depth\n' + ''.join(
        f'delete {i}\n' for i in range(0, 300, 3)) + 'show\ndepth\n'
    for _ in range(12):
        n = r.choice([8, 60, 1000])
        rows = [r.choice(['insert', 'insert', 'delete']) + f' {r.randrange(-n, n)}'
                if r.random() < .95 else r.choice(['show', 'depth']) for _ in range(3 * n)]
        yield '\n'.join(rows) + '\nshow\ndepth\n'


def rings(text):
    have, out = {}, []
    for line in text.splitlines():
        w = line.split(' ')
        if w[0] == 'ring':
            if int(w[2]) < 1:
                out.append('bad')
            else:
                have[w[1]] = (int(w[2]), [])
        elif w[0] == 'tag':
            h = 2166136261
            for c in w[1].encode():
                h = (h ^ c) * 16777619 % 2**32
            out.append(str(h))
        elif w[1] not in have:
            out.append('missing')
        elif w[0] == 'push':
            size, xs = have[w[1]]
            xs.append(int(w[2]))
            out.append('dropped' if len(xs) > size else 'kept')
            del xs[:-size]
        elif w[0] == 'sum':
            out.append(str(sum(have[w[1]][1])))
        else:
            del have[w[1]]
    return ''.join(l + '\n' for l in out) + 'live 0\n'


def rings_cases(r):
    yield 'ring a 2\npush a 5\npush a 6\npush a 7\nsum a\ntag a\n'
    yield 'ring a 0\npush a 1\nring a 1\nring a 3\npush a 4\ndrop a\nsum a\n'
    yield 'tag Hello\ntag zzzzzz\nring b -3\ndrop b\n'
    yield 'ring a 2\npush a 5\nring a 0\nsum a\nring a 1\nsum a\n'
    for _ in range(12):
        rows = []
        for _ in range(300):
            a = r.choice('abcd')
            rows.append(r.choice([f'ring {a} {r.randrange(-1, 6)}', f'sum {a}', f'drop {a}', f'tag {a}{r.randrange(99)}']
                                 + [f'push {a} {r.randrange(-10**12, 10**12)}'] * 5))
        yield '\n'.join(rows) + '\n'


def inversions(text):
    xs = list(map(int, text.split()))[1:]
    rank = {v: i + 1 for i, v in enumerate(sorted(set(xs)))}
    seen, total = [0] * (len(rank) + 1), 0
    for i, x in enumerate(xs):
        k, below = rank[x], 0
        while k:
            below += seen[k]
            k -= k & -k
        total += i - below
        k = rank[x]
        while k <= len(rank):
            seen[k] += 1
            k += k & -k
    return f'{total}\n'


def inversions_cases(r):
    yield '4\n3\n1\n2\n1\n'
    yield '3\n7\n7\n7\n'
    yield '0\n'
    yield '1\n5\n'
    yield f'3\n{HIGH}\n0\n{LOW}\n'
    for n in (50, 3000):
        yield f'{n}\n' + ''.join(f'{r.randrange(-n, n)}\n' for _ in range(n))
    n = 1000000
    yield f'{n}\n' + ''.join(f'{r.randrange(-10**9, 10**9)}\n' for _ in range(n))
    yield f'{n}\n' + ''.join(f'{-i}\n' for i in range(n))


def rangemax(text):
    v = list(map(int, text.split()))
    n, q = v[:2]
    rows = [v[2:2 + n]]
    while 2 ** len(rows) <= n:
        p, w = rows[-1], 2 ** (len(rows) - 1)
        rows.append([max(p[i], p[i + w]) for i in range(len(p) - w)])
    out = []
    for i in range(q):
        a, b = v[2 + n + 2 * i:4 + n + 2 * i]
        k = (b - a).bit_length() - 1
        out.append(max(rows[k][a], rows[k][b - 2 ** k]))
    return ''.join(f'{x}\n' for x in out)


def rangemax_cases(r):
    def make(n, q, wide):
        ask = []
        for _ in range(q):
            a = r.randrange(n)
            b = r.randrange(a, n) + 1
            if wide:
                a, b = r.randrange(n // 60), n - r.randrange(n // 60)
            ask.append(f'{a} {b}\n')
        return f'{n} {q}\n' + ''.join(f'{r.randrange(-10**9, 10**9)}\n' for _ in range(n)) + ''.join(ask)
    yield '4 3\n3\n-1\n9\n2\n0 2\n1 2\n0 4\n'
    yield '1 1\n-5\n0 1\n'
    yield f'2 2\n{LOW}\n{HIGH}\n0 1\n0 2\n'
    for n in (5, 64, 1000):
        yield make(n, 500, False)
    yield make(300000, 300000, True)
    yield make(300000, 300000, False)


def rules(text):
    out = []
    for line in text.splitlines():
        w = line.split(' ')
        a, b, c = (list(map(int, w[1:])) + [0])[:3]
        if w[0] == 'next':
            out.append((b + 1) % a if a > 0 and 0 <= b < a else 'invalid')
        elif w[0] == 'span':
            out.append(c - b if 0 <= b <= c <= a else 'invalid')
        else:
            out.append(max(b, min(a, c)) if b <= c else 'invalid')
    return ''.join(f'{v}\n' for v in out)


def rules_cases(r):
    yield 'next 5 1\nnext 5 4\nnext 5 5\nspan 9 2 7\nspan 9 7 2\nclamp 50 1 9\nclamp 5 9 1\n'
    yield 'next 0 0\nnext 1 0\nspan 0 0 0\nspan -1 0 0\nclamp -5 -3 -3\n'
    yield f'next {HIGH} {HIGH - 1}\nnext {HIGH} {HIGH}\nspan {HIGH} 0 {HIGH}\nclamp {LOW} {LOW} {HIGH}\nclamp {HIGH} {LOW} 0\nnext {LOW} {LOW}\nspan {HIGH} {LOW} {HIGH}\n'
    for _ in range(8):
        n = lambda: r.randrange(-3, 12)
        yield ''.join(r.choice([f'next {n()} {n()}\n', f'span {n()} {n()} {n()}\n', f'clamp {n()} {n()} {n()}\n']) for _ in range(300))


def rules_hold(folder, env):
    """Callers of `rules.snru` that must compile, and callers that must not."""
    good = ['rules::next(5, rules::next(5, 4))', 'rules::next(11, rules::span(10, 2, 7))',
            'rules::next(8, rules::clamp(arg_count(), 0, 7))', 'rules::clamp(arg_count(), rules::span(3, 1, 2), 3)']
    bad = ['rules::next(5, 5)', 'rules::next(9, arg_count())', 'rules::next(arg_count(), 0)', 'rules::span(arg_count(), 0, 0)',
           'rules::span(9, arg_count(), 9)', 'rules::span(9, 5, arg_count())', 'rules::clamp(5, arg_count(), 7)',
           'rules::next(10, rules::span(10, 0, 10))']
    main = folder / 'main.snru'
    own = main.read_text()
    std = 'mod std;\n' if 'std::' in (folder / 'rules.snru').read_text() else ''
    try:
        for call in good + bad:
            main.write_text(f'{std}mod rules;\nfn main() {{ println({call}); }}\n')
            p = subprocess.run(['saanru', 'build', 'main.snru', '--no-check', '-o', 'caller'], cwd=folder, env=env, capture_output=True, text=True)
            if (p.returncode == 0) != (call in good):
                return f'{call}: ' + (p.stderr[-250:] or 'compiles')
    finally:
        main.write_text(own)


def recurse(text):
    v = list(map(int, text.split()))
    count = 0
    for x in v[2:]:
        while x > 1:
            x = x // 2 if x % 2 == 0 else 3 * x + 1
            count += 1
    return f'{count}\n{v[1] * 3 ** v[0]}\n'


def recurse_cases(r):
    yield '2 5\n6\n1\n27\n'
    yield '0 1\n'
    yield f'12 30\n{2**32 - 1}\n{2**31}\n'
    for n in (1, 7, 100, 3000):
        yield f'{r.randrange(13)} {r.randrange(1, 31)}\n' + ''.join(f'{r.randrange(1, 2**32)}\n' for _ in range(n))


def recurse_runs(folder, env):
    """Both functions must do their work in the GPU's machine, here run by the host."""
    text, want = cases('recurse')[3]
    p = subprocess.run(['./main'], cwd=folder, input=text, env=dict(env, SAANRU_GPU='host', SAANRU_GPU_REPORT='1'), capture_output=True, text=True, timeout=60)
    if p.stdout.split() != want.split():
        return 'other output on the GPU machine: ' + p.stderr[-200:]
    for f in ('total', 'decay'):
        if f'gpu: {f}: done by the host' not in p.stderr:
            return f'{f} did not run there: ' + p.stderr[-200:]


def order_right(folder, env):
    r = random.Random('saanru-order')
    xs = [0, 1, 2**32 - 1, 0x01020304, 0x04030201, 0xFF00FF00, 0x80808080, 0x7F80007F] + [r.randrange(2**32) for _ in range(100000)]
    for part in ([], xs[:1], xs):
        want = [int.from_bytes(bytes(sorted(x.to_bytes(4, 'little'))), 'little') for x in part]
        p = subprocess.run(['./main'], cwd=folder, env=env, input=struct.pack(f'={len(part)}I', *part), capture_output=True, timeout=60)
        if p.returncode or p.stdout != struct.pack(f'={len(part)}I', *want):
            return f'wrong output for {len(part)} numbers, exit {p.returncode}'


PROGRAM = 'The program reads standard input and writes standard output.'
TASKS = {
    'intervals': ('synthesis', intervals, intervals_cases, f'''Write a program that merges ranges of whole numbers. {PROGRAM}
The first line is the number of ranges. Each further line is `a b`, the range from a to b, both included, with a <= b. Both fit a signed 64-bit integer, and may be its smallest or largest value.
Print the fewest ranges that cover the same whole numbers, one `a b` per line, smallest first. Ranges that touch, like `1 3` and `4 5`, become one.'''),
    'topwords': ('synthesis', topwords, topwords_cases, f'''Write a program that prints the most frequent words of a text. {PROGRAM}
The first line is a number k, everything after it is the text. A word is a longest run of the ASCII letters a-z and A-Z; every other byte separates words. Case does not matter; print words in lower case.
Print up to k lines `word count`, most frequent first, words with the same count in alphabetical order. The text may be a few hundred kilobytes, or have no words.'''),
    'calc': ('repair', calc, calc_cases, f'''This calculator gives wrong answers for some lines. Find what is wrong and repair it. {PROGRAM}
Each line is an expression of whole numbers, `+ - * /`, parentheses, unary minus and spaces. The usual rules hold: `*` and `/` before `+` and `-`, equal ones from left to right, and unary minus binds tighter than all of them and can be repeated. Division drops the fraction (-7 / 2 is -3). All values fit a signed 64-bit integer.
Print the value, or `error` for a line that is not a complete expression, has anything left over, or divides by zero. No line may end the program.'''),
    'runs': ('repair', runs, runs_cases, f'''This run-length encoder gives wrong output. Find what is wrong and repair it. {PROGRAM}
Each line becomes one line in which every run of the same character is written as its length and the character: `aaab` gives `3a1b`. A length is always one digit: a run of more than 9 is written in pieces of 9 and what is left, so 12 times `a` gives `9a3a`.'''),
    'bank': ('change', bank, bank_cases, f'''Add two commands to this program. {PROGRAM} What it does now must stay the same.
`transfer FROM TO AMOUNT` moves money. It prints `ok`, or `refused` and changes nothing when FROM has too little. FROM and TO may be the same.
`history NAME` prints every change of the balance of that account, oldest first, one number per line: deposits positive, withdrawals negative. A transfer that worked is a negative change of FROM, then a positive one of TO. Changes of 0 are listed too. Refused commands are not. For an account without changes print `none`.
A line with the wrong number of words is `unknown`, as before.'''),
    'stock': ('change', stock, stock_cases, f'''In this program items have a number as their id. Change it so that they have a name instead: any text without spaces. {PROGRAM}
`add NAME COUNT PRICE`, `list` and `value` work as before, except that `list` prints the items sorted by name, by the byte values of the characters.
Add `rename OLD NEW`. It prints `missing` if there is no item OLD, and otherwise nothing. If there is an item NEW already, the two become one: the counts are added and the price of NEW stays. Renaming an item to its own name changes nothing.'''),
    'lru': ('ownership', lru, lru_cases, f'''Write a program that is a cache for a limited number of texts. {PROGRAM}
The first line is the capacity, at least 1. Each further line is a command; keys and values are texts without spaces.
`put KEY VALUE` stores or replaces. If there are then more keys than the capacity, the one that was used longest ago goes. `get KEY` prints the value, or `-`. Both count as a use of the key, a `get` only if the key is there.
`keys` prints the keys in one line, most recently used first, with spaces between, or `empty`.'''),
    'tree': ('ownership', tree, tree_cases, f'''Write a program that keeps whole numbers in a plain binary search tree, without balancing. {PROGRAM} One command per line.
`insert X` adds a leaf where the search for X ends; nothing happens if X is there. `delete X` removes X if it is there: a node without a left child is replaced by its right child, one without a right child by its left child, and a node with both takes the smallest value of its right subtree, which is then deleted from that subtree.
`show` prints the values in one line, with spaces between: a node, then its left subtree, then its right subtree; or `empty`. `depth` prints the number of nodes on the longest path from the root down, 0 for an empty tree. The depth can reach 1000.'''),
    'rings': ('foreign', rings, rings_cases, f'''Write a program that uses the C library in `ring.h` and `ring.c`. Do not change these two files. {PROGRAM} One command per line; names are texts without spaces.
`ring NAME CAPACITY` makes a ring with `ring_new`. If the library refuses, print `bad` and leave a ring that has this name as it is. Otherwise a ring that had this name is freed and replaced. `push NAME X` prints `dropped` or `kept` as the library says. `sum NAME` prints the sum. `drop NAME` frees the ring; the name is then unknown. For an unknown name, these three print `missing`. `tag TEXT` prints `ring_tag` of the text.
When the input ends, free all rings and print `live N`, where N comes from `ring_live`. The numbers and sums must come from the library.'''),
    'digest': ('foreign', None, None, '''Write a shared library that programs in C and Python can load. It must export exactly these C functions:

    uint64_t digest_fnv1a(const uint8_t *bytes, int64_t bytes_len);
    int64_t digest_spread(const int64_t *xs, int64_t xs_len);
    void digest_scale(double *xs, int64_t xs_len, double by);

`digest_fnv1a` is the 64-bit FNV-1a hash: start with 14695981039346656037; for each byte, xor it in, then multiply by 1099511628211, modulo 2^64. `digest_spread` is the largest number minus the smallest, 0 for no numbers, and -1 if the difference does not fit a signed 64-bit integer. `digest_scale` multiplies each number by `by`, in place. Lengths can be 0. `check.py` is a short example of a caller; it does not test everything.'''),
    'inversions': ('optimize', inversions, inversions_cases, f'''This program is right but far too slow. Make it fast; the output must stay the same. {PROGRAM}
It counts the pairs in which an earlier number is larger than a later one. The first line is n, from 0 to 1000000, then come n numbers that fit a signed 64-bit integer. It must finish within 5 seconds for the largest n on this machine.'''),
    'rangemax': ('optimize', rangemax, rangemax_cases, f'''This program is right but far too slow. Make it fast; the output must stay the same. {PROGRAM}
The first line is `n q`, both at least 1 and at most 300000. Then come n numbers that fit a signed 64-bit integer, one per line, and q lines `from to`, positions that count from 0, with from < to. It prints the largest of the numbers at from, from+1, ..., to-1 for each. It must finish within 5 seconds for the largest n and q on this machine.'''),
    # These need features that only Saanru has, so there is no Rust to compare with.
    'rules': ('proved', rules, rules_cases, f'''Write a file `rules.snru` with three functions over `i64`, and a program `main.snru` that uses them.
`next(size, at)` is the position after `at` in a ring of `size` places: at + 1, or 0 after the last. Rule: size > 0 and 0 <= at < size. The result is again a position in the ring.
`span(size, from, to)` is to - from. Rule: size >= 0 and 0 <= from <= to <= size. The result is from 0 to size.
`clamp(x, low, high)` is the number nearest to x from low to high. Rule: low <= high. The result is from low to high.
Other programs will import `rules.snru`. A call for which the compiler cannot prove the rule must not compile, not even with `--no-check`; a check while the program runs is not enough. What is said about a result must be proved too, so that callers can build on it: `rules::next(5, rules::next(5, 4))` compiles.
{PROGRAM} Each line is `next SIZE AT`, `span SIZE FROM TO` or `clamp X LOW HIGH` with numbers that fit a signed 64-bit integer. Print the result, or `invalid` if the numbers break the rule.'''),
    'recurse': ('gpu', recurse, recurse_cases, f'''Write a program with two recursive functions that can run on the Apple GPU. {PROGRAM}
The first line is `n x`, with n from 0 to 12 and x from 1 to 30. Each further line is a number from 1 to 4294967295; there may be none, and there are at most 3000.
`total` gets a reference to a list of these numbers as `u32` and the part of it to look at, splits the part in two halves and adds up what `total` gives for them. For a single number it is the number of steps to 1, where a step halves an even number and turns an odd k into 3k + 1.
`decay` gets n and x, as `f32`. decay(0, x) is x, otherwise it is decay(n - 1, x / 2) + decay(n - 1, x / 4).
Print the total of all numbers, then decay(n, x) times 4 to the power n as a whole number, each on a line of its own. The build runs both functions on the GPU, called by the rest of the program.'''),
    'order': ('compute', None, None, '''Write a function `order(x: u32) -> u32` that sorts the four bytes of x: the smallest becomes the lowest byte of the result, the largest the highest. 0x01FF0280 gives 0xFF800201.
`saanru compute` builds it into a program that applies it to every number of its input, which is binary: unsigned 32-bit numbers in the byte order of the machine, and so is the output.'''),
}
# How to check that the feature did what was asked: None, or what is wrong.
FEATURES = {'rules': rules_hold, 'recurse': recurse_runs, 'order': order_right}

CHECK_PY = '''import ctypes, sys
lib = ctypes.CDLL("./digest.dylib" if sys.platform == "darwin" else "./digest.so")
lib.digest_fnv1a.restype = ctypes.c_uint64
lib.digest_spread.restype = ctypes.c_int64
b = b"hello"
print(hex(lib.digest_fnv1a((ctypes.c_uint8 * 5)(*b), ctypes.c_int64(5))), "should be 0xa430d84680aabd0b")
print(lib.digest_spread((ctypes.c_int64 * 3)(4, -2, 9), ctypes.c_int64(3)), "should be 11")
'''

CHECK_ORDER = '''import struct, subprocess
xs, want = (0x01FF0280, 7, 0), (0xFF800201, 0x07000000, 0)
out = subprocess.run(["./main"], input=struct.pack("=3I", *xs), stdout=subprocess.PIPE, check=True).stdout
print([hex(n) for n in struct.unpack("=3I", out)], "should be", [hex(n) for n in want])
'''
CHECKS = {'digest': CHECK_PY, 'order': CHECK_ORDER}

# Run in a process of its own: a bad library may end it.
GRADE_DIGEST = '''import ctypes, random, sys
lib = ctypes.CDLL(sys.argv[1])
I, D = ctypes.c_int64, ctypes.c_double
lib.digest_fnv1a.restype = ctypes.c_uint64
lib.digest_spread.restype = I
lib.digest_scale.restype = None
r = random.Random(77)
def fnv(b):
    n = len(b)
    h = 14695981039346656037
    for c in b: h = (h ^ c) * 1099511628211 % 2**64
    got = lib.digest_fnv1a((ctypes.c_uint8 * n)(*b), I(n))
    assert got == h, ("fnv1a", n, got, h)
def spread(xs):
    want = max(xs) - min(xs) if xs else 0
    want = want if want < 2**63 else -1
    got = lib.digest_spread((I * len(xs))(*xs), I(len(xs)))
    assert got == want, ("spread", xs[:4], got, want)
def scale(xs, by):
    a = (D * len(xs))(*xs)
    lib.digest_scale(a, I(len(xs)), D(by))
    assert list(a) == [x * by for x in xs], ("scale", xs[:4], by)
for b in (b"", b"a", b"hello", bytes(range(256)), bytes(r.randrange(256) for _ in range(5000))): fnv(b)
L, H = -2**63, 2**63 - 1
for xs in ([], [5], [L], [L, H], [H, L], [L, -1], [L, 0], [0, H], [-1, H], [3, 3], [L, L + 5]): spread(xs)
for _ in range(50): spread([r.randrange(L, H) >> r.randrange(60) for _ in range(r.randrange(1, 40))])
scale([], 2.0); scale([1.5, -2.0, 0.0], 3.0); scale([r.random() for _ in range(999)], 0.1)
print("fine")
'''


def cases(name):
    """(input, expected output) pairs; the first two are the examples shown."""
    _, answer, make, _ = TASKS[name]
    return [(text, answer(text)) for text in make(random.Random(f'saanru-{name}'))]
