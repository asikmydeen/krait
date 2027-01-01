"""Exercise the picker at the filter and controlling-terminal interfaces."""
import argparse
import base64
import fcntl
import json
import itertools
import random
import os
from pathlib import Path
import pty
import resource
import re
import select
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time


class Terminal:
    """Keep the tty's session leader alive to inspect its settings after the child exits."""

    def __init__(self, argv, data, rows=10, cols=50):
        master, slave = pty.openpty()
        self.master = master
        self.slave = slave
        self.resize(rows, cols, notify=False)
        r, w = os.pipe()
        self.report = os.fdopen(r, 'rb', buffering=0)
        self.bytes = bytearray()
        self.answered = 0
        self.supervisor = os.fork()
        if self.supervisor == 0:
            os.close(master)
            os.close(r)
            try:
                os.setsid()
                fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
                before = termios.tcgetattr(slave)
                locale = 'en_US.UTF-8' if sys.platform == 'darwin' else 'C.UTF-8'
                env = dict(os.environ, TERM='xterm-256color', LC_ALL=locale,
                           FZF_DEFAULT_OPTS='', FZF_DEFAULT_COMMAND='', FZF_DEFAULT_OPTS_FILE='')
                with tempfile.TemporaryFile() as stream:
                    stream.write(data)
                    stream.seek(0)
                    started = time.monotonic()
                    child = subprocess.Popen(argv, stdin=stream, stdout=subprocess.PIPE,
                                             stderr=subprocess.PIPE, env=env)
                    os.write(w, f'{child.pid} {started}\n'.encode())
                    out, err = child.communicate()
                usage = resource.getrusage(resource.RUSAGE_CHILDREN)
                after = termios.tcgetattr(slave)
                # Darwin sets PENDIN when returning from raw input to canonical
                # input. This is kernel queue state, independent of the tty modes.
                for attrs in (before, after):
                    attrs[3] &= ~getattr(termios, 'PENDIN', 0)
                report = dict(status=child.returncode, stdout=base64.b64encode(out).decode(),
                              stderr=err.decode(errors='replace'), restored=before == after,
                              cpu=usage.ru_utime + usage.ru_stime,
                              peak_rss=int(usage.ru_maxrss * (1 if sys.platform == 'darwin' else 1024)))
                os.write(w, json.dumps(report).encode() + b'\n')
                os._exit(0)
            except BaseException as e:
                os.write(w, json.dumps({'error':repr(e)}).encode() + b'\n')
                os._exit(1)
        os.close(w)
        pid, started = self.report.readline().split()
        self.pid = int(pid)
        self.started = float(started)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        if self.pid:
            try:
                os.kill(self.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        os.waitpid(self.supervisor, 0)
        self.report.close()
        os.close(self.master)
        os.close(self.slave)

    def resize(self, rows, cols, notify=True):
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack('HHHH', rows, cols, 0, 0))
        if notify:
            os.kill(self.pid, signal.SIGWINCH)

    def read(self, timeout):
        if select.select([self.master], [], [], timeout)[0]:
            try:
                block = os.read(self.master, 65536)
            except OSError:
                return b''
            self.bytes.extend(block)
            # Respond to terminal capability/cursor queries (fzf waits for
            # these replies on startup). Requests can span PTY reads.
            for m in re.finditer(rb'\x1b\[(?:6n|\?2004\$p)', self.bytes[max(0, self.answered - 10):]):
                if m.end() + max(0, self.answered - 10) <= self.answered:
                    continue
                reply = b'\x1b[1;1R' if m.group().endswith(b'6n') else b'\x1b[?2004;2$y'
                os.write(self.master, reply)
            self.answered = len(self.bytes)
            return block
        return b''

    def expect(self, text, start=0):
        deadline = time.monotonic() + 8
        while text not in self.bytes[start:]:
            if time.monotonic() >= deadline:
                raise AssertionError((text,self.bytes[-1000:]))
            self.read(0.05)

    def send(self, data):
        at = len(self.bytes)
        os.write(self.master, data)
        return at

    def finish(self):
        deadline = time.monotonic() + 6
        while not select.select([self.report], [], [], 0)[0]:
            if time.monotonic() >= deadline:
                raise AssertionError(('picker did not finish', self.bytes[-1000:]))
            self.read(0.02)
        result = json.loads(self.report.readline())
        self.pid = 0
        while self.read(0.01):
            pass
        assert 'error' not in result, result
        result['stdout'] = base64.b64decode(result['stdout'])
        return result


def check_filter(binary):
    cases = [
        ([], b'abc\na_b_c\na/bc\nab/c\nxyz\nabc\n', 'abc', b'abc\nabc\na/bc\nab/c\na_b_c\n'),
        (['--no-sort'], b'ABC\nabc\nAbc\n', 'abc', b'ABC\nabc\nAbc\n'),
        ([], b'ABC\nabc\nAbc\n', 'Abc', b'Abc\n'),
        (['--exact'], b'a-bc\nabc\nxabc\n', 'abc', b'abc\nxabc\n'),
        ([], b'cli/main\nlib/test\nlib/main\nlib/test/main\n', 'lib !test', b'lib/main\n'),
        ([], '摸鱼\n猫\n摸猫🐟\n'.encode(), '摸🐟', '摸猫🐟\n'.encode()),
        ([], b'\nabc\n', '', b'\nabc\n'),
        ([], b'abc\n', 'xyz', b''),
    ]
    for opts,data,query,want in cases:
        p = subprocess.run([binary, *opts, '-f', query], input=data, capture_output=True)
        assert (p.returncode,p.stdout,p.stderr) == (0 if want else 1,want,b''), (query,p)
    p = subprocess.run([binary, '--file'], input=b'', capture_output=True)
    assert p.returncode == 2 and not p.stdout and b'missing' in p.stderr, p
    print(f'{len(cases) + 1} filter and CLI cases passed')


def check_scores(binary):
    # Independent oracle: enumerate every increasing embedding in a short word.
    # This exercises repeated letters, gaps, case folds and multibyte boundaries.
    rng = random.Random(2718)
    words = [''.join(rng.choices('abAB_/-猫', k=rng.randrange(1, 10))) for _ in range(180)]
    words += ['aaA', 'a_a_A', 'aAA', 'A猫a', '猫A猫', 'a/a', 'a/A', 'a-A']
    def best(query, word):
        scores = []
        fold = not any('A' <= c <= 'Z' for c in query)
        for positions in itertools.combinations(range(len(word)), len(query)):
            score = 0
            for j, i in enumerate(positions):
                c, q = word[i], query[j]
                if c != q and not (fold and c.lower() == q.lower()):
                    break
                prev = word[i - 1] if i else ''
                boundary = (16 if not i else 10 if prev == '/' else 8 if prev in '_-'
                            else 9 if prev.islower() and c.isupper() else 0)
                gap = i - positions[j-1] - 1 if j else 0
                score += (16 if c == q else 15)
                score += boundary if not j else (12 if gap == 0 else boundary - 2 - gap)
            else:
                scores.append(score)
        return max(scores) if scores else None
    queries = ['a', 'aa', 'aaa', 'aba', 'bA', 'aB', '猫', '猫a', '猫猫', 'a猫a', 'A猫A']
    data = ('\n'.join(words) + '\n').encode()
    for q in queries:
        hits = [(i, v) for i,w in enumerate(words) if (v := best(q,w)) is not None]
        hits.sort(key=lambda h: (-h[1], len(words[h[0]].encode()), h[0]))
        want = ''.join(words[i] + '\n' for i,_ in hits).encode()
        p = subprocess.run([binary,'-f',q], input=data, capture_output=True)
        assert (p.returncode,p.stdout,p.stderr) == (0 if hits else 1,want,b''), q
    print(f'{len(queries)} exhaustive-score comparisons passed over {len(words)} candidates')


def check_window(binary):
    data = 'Alpha\nBeta\n猫咪\nCafé\n'.encode()
    def result(t, status, out):
        r = t.finish()
        assert (r['status'],r['stdout'],r['restored']) == (status,out,True), r
        assert not r['stderr'], r
        assert b'\x1b[?2004l' in t.bytes and b'\x1b[?1006l' in t.bytes, t.bytes[-200:]
    with Terminal([binary], data) as t:
        t.expect('猫咪'.encode())
        t.expect('Café'.encode())
        t.send(b'\x1b[O\x1b[I')
        t.send(b'\x1b[B\r')
        result(t, 0, b'Beta\n')
    with Terminal([binary], data) as t:
        t.expect(b'Beta')
        start = t.send(b'\x1b[200~' + '猫'.encode() + b'\x1b[201~')
        t.expect(b'1 / 4', start)
        t.resize(4, 12)
        t.send(b'\r')
        result(t, 0, '猫咪\n'.encode())
    with Terminal([binary], data) as t:
        t.expect(b'Beta')
        t.send(b'\x1b[<0;1;4M\r')
        result(t, 0, b'Beta\n')
    with Terminal([binary], data) as t:
        t.expect(b'Beta')
        t.send(b'\x1b[<65;1;3M\r')
        result(t, 0, b'Beta\n')
    with Terminal([binary], data) as t:
        t.expect(b'Beta')
        t.send(b'\x03')
        result(t, 130, b'')
    dangerous = b'one\x1b]52;c;PICKER_TEXT\x07\n'
    with Terminal([binary], dangerous) as t:
        t.expect(b'PICKER_TEXT')
        assert b'\x1b]52;' not in t.bytes
        t.send(b'\r')
        result(t, 0, dangerous)
    with Terminal([binary], data) as t:
        t.expect(b'Beta')
        os.kill(t.pid, signal.SIGTERM)
        r = t.finish()
        assert r['status'] != 0 and r['restored'] and not r['stdout'], r
        assert b'\x1b[?2004l' in t.bytes and b'\x1b[?1006l' in t.bytes, t.bytes[-240:]
    print('7 controlling-tty cases passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument('picker', nargs='?', type=Path)
    source.add_argument('--compiler', type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        if args.compiler:
            binary = str(Path(tmp) / 'picker')
            main = Path(__file__).resolve().parent / 'src/main.snru'
            subprocess.run([args.compiler.resolve(), 'build', main, '-o', binary], check=True)
        else:
            binary = str(args.picker.resolve())
        check_filter(binary)
        check_scores(binary)
        check_window(binary)
