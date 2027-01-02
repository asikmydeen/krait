#!/usr/bin/env python3
"""`std::fs::watch`: whether a program that hears only of the changes knows what is in the folder.

It makes, writes, moves and removes files and folders at random, applies what the program says to a list of names, and
compares that with the folder itself. The program also sleeps while 10,000 files are made, is stopped as a whole so that the
system has to keep the changes, and gives watchers back while a task still waits for one.

usage: python3 -B tests/follow_test.py [SAANRU] [--runs N] [--seed S] [--cc-flags FLAGS]
"""
import argparse
import functools
import json
import os
import random
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAC = sys.platform == "darwin"
failed = 0
print = functools.partial(print, flush=True)
PROGRAM = """mod std;
use std::fs::Change;
use std::result::{Maybe, Result};

fn say(what: str, path: str) { println(what, std::json::quote(path)); }

/// Watchers that end while a task waits for the next change, and those of which nothing was asked.
fn ends(path: str) {
    for i in 0..60 {
        let w = std::fs::watch(path).unwrap();
        if i % 2 == 0 {
            let t = w.next();
            std::task::pause();
            let gone = w;
            let e = t.await_for(1);
            waits(gone, t);
        }
    }
    println("done");
    read_line();
}
fn waits(w: std::fs::Watcher, t: std::task::Task<Change>) {
    drop_it(w);
    match t.await { Change::Ended(why) => {} _ => println("not ended") }
}
fn drop_it(w: std::fs::Watcher) {}

fn main() {
    if arg_count() > 2 && arg(2) == "ends" { ends(arg(1)); return; }
    let more = if arg_count() > 2 { str_from(arg(2)) } else { str_from("") };
    match std::fs::watch(arg(1)) {
        Result::Err(why) => println("!", std::json::quote(why)),
        Result::Ok(w) => {
            println("ready");
            // It hears nothing until this is there.
            if more != "" { file_write(format("{}.ready", [str_from(more)]), ""); while !file_exists(more) { sleep_ms(20); } }
            loop {
                match w.next().await {
                    Change::Created(p) => say("+", p),
                    Change::Modified(p) => say("~", p),
                    Change::Removed(p) => say("-", p),
                    Change::Reread(p) => say("?", p),
                    Change::Ended(why) => { say("!", why); break; }
                }
            }
        }
    }
}
"""


def expect(what, want, got):
    global failed
    if want != got:
        failed += 1
        print(f"FAIL ({what}): it is\n  {str(got)[:1500]}\nand should be\n  {str(want)[:1500]}")


def listed(folder):
    """All that is in it, without following links."""
    out = set()
    for at, folders, files in os.walk(folder):
        out.update(os.path.join(at, n) for n in folders + files)
    return out


class Watched:
    """The program, and what it must believe to be in the folder."""

    def __init__(self, exe, folder, given=None, *more, cwd=None):
        self.folder, self.given = str(folder), str(given or folder)
        self.names, self.told, self.lines, self.why = listed(folder), {}, 0, None
        self.lock = threading.Lock()
        self.p = subprocess.Popen([exe, self.given, *more], stdout=subprocess.PIPE, text=True, cwd=cwd)
        self.first = None
        threading.Thread(target=self.hear, daemon=True).start()
        until = time.monotonic() + 60
        while self.first is None and not (more and os.path.exists(more[0] + ".ready")) and time.monotonic() < until:
            time.sleep(0.005)

    def real(self, path):
        rest = path[len(self.given):].lstrip("/") if path.startswith(self.given) else None
        return None if rest is None else os.path.join(self.folder, rest) if rest else self.folder

    def hear(self):
        self.first = self.p.stdout.readline().rstrip("\n")
        for line in self.p.stdout:
            if not line.endswith("\n"):
                return      # it was killed
            what, path = line[0], json.loads(line[2:])
            with self.lock:
                self.lines += 1
                if what == "!":
                    self.why = path
                    continue
                at = self.real(path)
                if at is None:
                    self.why = f"a path that is not in the folder: {path}"
                    continue
                self.told[at] = self.told.get(at, "") + what
                if what == "+":
                    self.names.add(at)
                elif what in "-?":
                    self.names = {n for n in self.names if n != at and not n.startswith(at + "/")}
                    if what == "?":
                        self.names |= listed(at) | ({at} if at != self.folder and os.path.lexists(at) else set())

    def settles(self, what, seconds=60):
        """Until it knows all of the folder."""
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            there = listed(self.folder)
            with self.lock:
                if self.names == there:
                    return True
            time.sleep(0.02)
        with self.lock:
            expect(what, (0, [], []), (len(self.names ^ there), sorted(self.names - there)[:5], sorted(there - self.names)[:5]))
        return False

    def ends(self, what, why):
        try:
            self.p.wait(30)
        except subprocess.TimeoutExpired:
            pass
        time.sleep(0.05)
        with self.lock:
            expect(what, (0, why), (self.p.poll(), self.why))
        self.close()

    def close(self):
        self.p.kill()
        self.p.wait()


NAMES = ["a", "b", "c d", "é", "x%20y", "two\nlines", "q\"", "long" * 30]


def at_random(exe, tmp, seed):
    r = random.Random(seed)
    top = tmp / f"run{seed}"
    folder, beside = top / "in", top / "out"
    folder.mkdir(parents=True)
    beside.mkdir()
    (folder / "before/deep").mkdir(parents=True)
    (folder / "before/deep/file").write_text("x")
    given, cwd = [(folder, None), (f"{folder}/", None), ("in", top), (top / "link", None)][seed % 4]
    (top / "link").symlink_to("in")
    w = Watched(exe, folder, given, cwd=cwd)
    expect(f"seed {seed}: it begins", "ready", w.first)
    written = set()
    for step in range(120):
        there = [Path(p) for p in sorted(listed(folder)) if not os.path.islink(p)]
        folders, files = [folder] + [p for p in there if p.is_dir()], [p for p in there if p.is_file()]
        at = r.choice(folders)
        name = at / r.choice(NAMES)
        kind = r.randrange(10)
        try:
            if kind < 3 and not name.exists():
                name.write_text("new")
            elif kind == 3:
                (name / "p/q").mkdir(parents=True)
                (name / "p/q/f").write_text("x")
            elif kind == 4 and files:
                f = r.choice(files)
                with open(f, "a") as out:
                    out.write("more")
                written.add(str(f))
            elif kind == 5 and files:
                r.choice(files).unlink()
            elif kind == 6 and at != folder:
                shutil.rmtree(at)
            elif kind == 7:
                r.choice(files + folders[1:]).rename(name)
            elif kind == 8:
                # Out of what is watched, and perhaps back.
                other = beside / str(step)
                r.choice(files + folders[1:]).rename(other)
                if r.random() < 0.6:
                    other.rename(folder / f"back{step}")
            elif kind == 9 and not name.exists():
                name.symlink_to(beside)
        except (OSError, IndexError):
            pass
        if r.random() < 0.1:
            time.sleep(r.random() * 0.1)
    (folder / "last").write_text("x")
    w.settles(f"seed {seed}: what it knows")
    for f in written:
        if os.path.isfile(f):
            expect(f"seed {seed}: {f} was written", True, any(c in w.told.get(f, "") for c in "~+") or any("?" in t for t in w.told.values()))
    # One write into a file that is there says just that, once nothing else is on its way.
    time.sleep(0.3)
    with w.lock:
        w.told.clear()
    with open(folder / "last", "a") as out:
        out.write("more")
    until = time.monotonic() + 20
    while "~" not in w.told.get(str(folder / "last"), "") and time.monotonic() < until:
        time.sleep(0.02)
    expect(f"seed {seed}: a write", True, "~" in w.told.get(str(folder / "last"), ""))
    if seed % 2:
        shutil.rmtree(folder)
        (top / "link").unlink()
    else:
        folder.rename(top / "elsewhere")
    w.ends(f"seed {seed}: without the folder", "the folder is gone")


def many(exe, tmp):
    def make(folder, count):
        for i in range(count):
            at = folder / f"d{i % 100}/e{i % 7}"
            at.mkdir(parents=True, exist_ok=True)
            (at / f"f{i}").write_text("x")
    folder = tmp / "many"
    folder.mkdir()
    # A program that hears all the time.
    w = Watched(exe, folder)
    make(folder, 10_000)
    if w.settles("10,000 files"):
        print(f"10,000 files: {w.lines} changes, {sum(t.count('?') for t in w.told.values())} times to read again")
    make(folder / "more", 700)
    time.sleep(0.5)
    # It is stopped, so what comes waits in the system.
    w.p.send_signal(signal.SIGSTOP)
    shutil.rmtree(folder / "d1")
    make(folder / "more", 10_000)
    w.p.send_signal(signal.SIGCONT)
    if w.settles("10,000 files while it was stopped"):
        print(f"the same while it was stopped: {sum(t.count('?') for t in w.told.values())} times to read again")
    w.close()
    # It does not ask for a while, and there are more changes than wait for it.
    slow = tmp / "slow"
    slow.mkdir()
    w = Watched(exe, slow, None, str(tmp / "go"))
    make(slow, 12_000)
    time.sleep(1)
    (tmp / "go").write_text("")
    if w.settles("a program that is late"):
        expect("a program that is late reads again", True, "?" in w.told.get(str(slow), ""))
        expect("and hears no more than what waited", True, w.lines < 20_000)
    (slow / "after").write_text("")
    w.settles("after that")
    w.close()


def ends(exe, tmp, is_watched):
    """No thread, no open file and no memory of a watcher that is gone."""
    folder = tmp / "ends"
    folder.mkdir()
    # A Mac can tell a new watcher of what was made a moment before it. The system tells all in order, so once this one has
    # heard of the folders, the next ones do not.
    w = Watched(exe, folder)
    (folder / "a/b").mkdir(parents=True)
    w.settles("before watchers end")
    w.close()
    p = subprocess.Popen([exe, str(folder), "ends"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    expect("watchers that end", "done", p.stdout.readline().strip())

    if MAC:
        # The system keeps some threads for whatever queue comes next, more of them on a busy machine, and takes them away
        # when it likes.
        for _ in range(60):
            threads = subprocess.run(["ps", "-M", str(p.pid)], capture_output=True, text=True).stdout.count("\n") - 1
            if threads < 10: break
            time.sleep(0.5)
        files = subprocess.run(["lsof", "-p", str(p.pid)], capture_output=True, text=True).stdout
        expect("threads and open files", (True, 0), (threads < 10, files.count("fsevents") + files.count(str(folder))))
    else:
        files = [os.readlink(f"/proc/{p.pid}/fd/{f}") for f in os.listdir(f"/proc/{p.pid}/fd")]
        # The tasks have one bell of their own, and ThreadSanitizer a thread.
        expect("threads and open files", (1 + is_watched, 0, True), (len(os.listdir(f"/proc/{p.pid}/task")), sum("inotify" in f for f in files), sum("eventfd" in f for f in files) <= 1))
    if MAC and shutil.which("leaks"):
        r = subprocess.run(["leaks", str(p.pid)], capture_output=True, text=True)
        expect("leaks", True, " 0 leaks for 0 total leaked bytes" in r.stdout or r.stdout[-1500:])
    p.communicate("\n", 30)
    expect("status", 0, p.returncode)
    w = Watched(exe, folder / "no", folder / "no")
    expect("no such folder", f'! "cannot watch {folder}/no: No such file or directory (os error 2)"', w.first)
    w.close()


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("saanru", nargs="?", default=str(ROOT / "target/release/saanru"))
    ask.add_argument("--runs", type=int, default=8)
    ask.add_argument("--seed", type=int, default=1)
    ask.add_argument("--cc-flags")
    args = ask.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder).resolve()
        (tmp / "watch.snru").write_text(PROGRAM)
        built = subprocess.run([os.path.abspath(args.saanru), "build", "watch.snru", "-o", "watch", *(["--cc-flags", args.cc_flags] if args.cc_flags else [])], cwd=tmp, capture_output=True, text=True)
        if built.returncode:
            sys.exit(built.stderr)
        exe = str(tmp / "watch")
        for seed in range(args.seed, args.seed + args.runs):
            at_random(exe, tmp, seed)
        many(exe, tmp)
        ends(exe, tmp, "thread" in (args.cc_flags or ""))
    print(f"watching: {args.runs} runs from seed {args.seed}; {failed} wrong")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
