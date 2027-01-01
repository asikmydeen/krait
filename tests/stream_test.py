#!/usr/bin/env python3
"""Input piece by piece: `std::io::Reader`, `read_line` and `stdin_read_all`, in both backends.

Random contents are read with random calls, from a file, from stdin and from a pipe that is slow
now and then, and have to be what Python finds in them. Half of them are not all UTF-8. Then what a
program does while it waits: the user sees the question, other tasks go on, and two that read take
turns. A file is closed with its last reader, also when a task that waits for more has to stop: who
writes to it finds that out. At last the tool of
`benchmarks/packages/dates_log.snru` reads a small log and a large one, from a file and from a pipe.
It has to print what the same tool prints that has all of the file in memory, and what Python says,
in the same memory for both logs.

usage: python3 tests/stream_test.py SAANRU [--runs N] [--seed S] [--large MB] [--cc-flags FLAGS]
With flags for the C compiler, such as `-fsanitize=address,undefined`, it leaves out the logs.
"""
import argparse
import os
import random
import re
import resource
import select
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# The first argument is a path, or `-` for stdin. The others say what to read, over and over: `l` is a
# line, a number a chunk, `r` is `read_line()` and `a` `stdin_read_all()`.
CALLS = r"""mod std;
use std::io::Reader;
use std::result::{Maybe, Result};

fn say(what: str, text: str) { println(what, text.len(), text.valid_up_to(), text); }

fn main() -> Result<(), String> {
    let input = if arg(1) == "-" { Reader::stdin() } else { Reader::open(arg(1))? };
    let mut i = 2;
    loop {
        let what = arg(i);
        i = if i + 1 < arg_count() { i + 1 } else { 2 };
        if what == "r" { say("line", read_line()); continue; }
        if what == "a" { say("rest", stdin_read_all()); return Result::Ok(()); }
        match if what == "l" { input.line()? } else { input.chunk(str_parse_int(what))? } {
            Maybe::Yes(text) => say("text", text),
            Maybe::No => { println("end"); return Result::Ok(()); }
        }
    }
}
"""

# Answers each line before it asks for the next one, and counts meanwhile.
WAITS = r"""mod std;
use std::io::Reader;
use std::result::{Maybe, Result};
use std::task::Shared;

fn main() -> Result<(), String> {
    let ticks = Shared::new(0);
    let own = ticks.clone();
    async { loop { sleep_ms(5); own.set(own.get() + 1); } };
    println("ready");
    let input = Reader::stdin();
    while let Maybe::Yes(line) = input.line()? {
        println(line, ticks.get() > 0);
        ticks.set(0);
    }
    println("read_line", read_line() == "", stdin_read_all() == "");
    Result::Ok(())
}
"""

# Says how often another task had a turn after the first line.
STEADY = r"""mod std;
use std::io::Reader;
use std::result::Result;
use std::task::Shared;

fn main() -> Result<(), String> {
    let ticks = Shared::new(0);
    let own = ticks.clone();
    async { loop { sleep_ms(1); own.set(own.get() + 1); } };
    println("ready");
    let input = Reader::stdin();
    input.line()?;
    ticks.set(0);
    while input.line()?.is_yes() {}
    println(ticks.get());
    Result::Ok(())
}
"""

THERE = r"""mod std;
use std::io::Reader;
use std::result::Result;
use std::task::pause;

fn main() -> Result<(), String> {
    let other = async { for i in 0..3 { println("other", i); pause(); } };
    let input = Reader::stdin();
    let mut lines = 0;
    while input.line()?.is_yes() { lines += 1; }
    println("lines", lines);
    other.await;
    Result::Ok(())
}
"""

# Ten tasks take lines from one stdin, after others that have to stop in the middle of the first one.
SHARED = r"""mod std;
use std::io::Reader;
use std::result::{Maybe, Result};
use std::task::{attempt, pause, Shared};
use std::vec::Vec;

// All lines have 5,000 bytes. A task that does something else in between may want to read when a part of
// the input has just come for another one.
fn sum(all: &Shared<i64>, count: &Shared<i64>, chunks: bool, pauses: i64) -> Result<(), String> {
    let input = Reader::stdin();
    while let Maybe::Yes(text) = if chunks { input.chunk(5001)? } else { input.line()? } {
        assert(text.len() == if chunks { 5001 } else { 5000 }, "all of a line");
        all.set(all.get() + str_parse_int(text.trim()));
        count.set(count.get() + 1);
        for i in 0..pauses { pause(); }
    }
    Result::Ok(())
}

fn main() {
    let all = Shared::new(0);
    let count = Shared::new(0);
    let none = [0];
    for i in 0..4 {
        let failed = attempt(|| -> i64 {
            let v = [i];
            let r = &v;
            let t = async {
                let input = Reader::stdin();
                match r[0] {
                    0 => println(input.line().is_ok()),
                    1 => println(input.chunk(4000).is_ok()),
                    2 => println(read_line()),
                    _ => println(stdin_read_all()),
                }
            };
            sleep_ms(1);
            1 / none[0]
        });
        println(failed.is_ok());
    }
    let mut tasks = Vec::new();
    for i in 0..10 {
        let all = all.clone();
        let count = count.clone();
        tasks.push(async { sum(&all, &count, i % 2 == 1, 1 + 9 * i).is_ok() });
    }
    for t in tasks { print(t.await, ""); }
    println(count.get(), all.get());
}
"""

# Reads stdin and the pipe that the argument names. A line that nobody has got yet stays whole: when who
# reads it has to stop, and when somebody else wants a chunk.
INPUTS = r"""mod std;
use std::io::Reader;
use std::result::{Maybe, Result};
use std::task::attempt;

fn main() -> Result<(), String> {
    let other = Reader::open(arg(1))?;
    let none = [0];
    let failed = attempt(|| -> i64 {
        let v = [1];
        let r = &v;
        let t = async { println(Reader::stdin().line().is_ok(), r[0]); };
        sleep_ms(20);
        1 / none[0]
    });
    println("stopped", failed.is_err());
    println("other", other.line()?.unwrap());
    println("stdin", Reader::stdin().line()?.unwrap());
    let x = async { println("line", Reader::stdin().line().unwrap().unwrap()); };
    let y = async {
        while let Maybe::Yes(line) = other.line().unwrap() {
            println("other", line);
            // As much as the other task has of its line.
            if line == "two" { println("chunk", Reader::stdin().chunk(12).unwrap().unwrap()); }
        }
    };
    x.await;
    y.await;
    Result::Ok(())
}
"""

# The second argument says who has the file that the first one names, and how it goes. At each `look` the
# one who writes finds out whether it is still open.
GIVES = r"""mod std;
use std::io::Reader;
use std::result::{Maybe, Result};
use std::vec::Vec;

struct Log { from: Reader, lines: i64 }

fn take(input: Reader) { input.chunk(1); }
fn take_log(log: Log) { log.from.chunk(1); }

fn look() { println("look"); read_line(); }

fn main() -> Result<(), String> {
    let path = arg(1);
    let none = [0];
    match arg(2) {
        "given away" => { let input = Reader::open(path)?; take(input); look(); }
        "in a struct" => { let input = Reader::open(path)?; let log = Log { from: input, lines: 0 }; take_log(log); look(); }
        "in a block" => { let input = Reader::open(path)?; { let other = input; } look(); }
        "in an arm" => { match Reader::open(path) { Result::Ok(input) => { take(input); look(); } Result::Err(e) => println(e) } }
        "in a list" => { let mut all = Vec::new(); all.push(Reader::open(path)?); take(all.pop()); look(); }
        "replaced" => { let mut input = Reader::open(path)?; input = Reader::text("text"); look(); println(input.line()?.unwrap()); }
        "two have it" => { let input = Reader::open(path)?; let copy = input.clone(); take(input); look(); take(copy); look(); }
        _ => {}
    }
    Result::Ok(())
}
"""
GIVEN = {
    "given away": ["gone"],
    "in a struct": ["gone"],
    "in a block": ["gone"],
    "in an arm": ["gone"],
    "in a list": ["gone"],
    "replaced": ["gone", "text"],
    "two have it": ["open", "gone"],
}

# The same with a task that has to stop while it waits for more.
STOPS = GIVES.replace("use std::vec::Vec;", "use std::task::attempt;\nuse std::vec::Vec;").replace("fn main()", r"""fn stop(input: &Reader, chunk: bool, ms: i64) {
    let none = [0];
    let stopped = attempt(|| -> i64 {
        let t = async { println(if chunk { input.chunk(100).is_ok() } else { input.line().is_ok() }); };
        sleep_ms(ms);
        1 / none[0]
    });
    assert(stopped.is_err(), "it was stopped");
}

fn main()""").replace("        _ => {}\n", r"""        "a line" => { { let input = Reader::open(path)?; stop(&input, false, 20); } look(); }
        "a chunk" => { { let input = Reader::open(path)?; stop(&input, true, 20); } look(); }
        "twice" => { { let input = Reader::open(path)?; stop(&input, true, 5); stop(&input, false, 5); } look(); }
        "in what fails" => {
            println(attempt(|| -> i64 { let input = Reader::open(path).unwrap(); stop(&input, false, 20); 1 / none[0] }).is_err());
            look();
        }
        "a copy stays" => {
            let copy = { let input = Reader::open(path)?; stop(&input, false, 20); input.clone() };
            look();
            println(copy.chunk(4)?.unwrap());
            take(copy);
            look();
        }
        "a task has it" => {
            println(attempt(|| -> i64 { let input = Reader::open(path).unwrap(); let t = async { input.line().is_ok() }; 1 / none[0] }).is_err());
            look();
        }
        "in an arm of a task" => {
            let t = async { match Reader::open(path) { Result::Ok(input) => { take(input); look(); } Result::Err(e) => println(e) } };
            t.await;
        }
        "many" => { for i in 0..300 { let input = Reader::open(path)?; stop(&input, i % 2 == 0, 0); } println("300 times"); }
        _ => {}
""")
STOPPED = {
    "a line": ["gone"],
    "a chunk": ["gone"],
    "twice": ["gone"],
    "in what fails": ["true", "gone"],
    "a copy stays": ["open", "half", "gone"],
    # That uses no variable of the function that failed, so it goes on and waits for its line.
    "a task has it": ["true", "open"],
    # A variable of a task or another closure keeps what it gives away until its block ends.
    "in an arm of a task": ["open"],
    **GIVEN,
}

THREADS = r"""mod std;
use std::io::Reader;
use std::result::{Maybe, Result};

fn work(file: str) -> Result<(), String> {
    let input = Reader::stdin();
    let mut sum = 0;
    let mut n = 0;
    while let Maybe::Yes(line) = input.line()? { sum += str_parse_int(line); n += 1; }
    file_write(file, format("{} {}", [int_to_str(n), int_to_str(sum)]));
    Result::Ok(())
}

fn main() {
    let a = spawn(|| { work(arg(1)); });
    let b = spawn(|| { work(arg(2)); });
    let c = spawn(|| { work(arg(3)); });
    join(a); join(b); join(c);
}
"""

ASKS = r"""mod std;
use std::io::Reader;
use std::result::{Maybe, Result};

fn main() -> Result<(), String> {
    print("name? ");
    let first = read_line();
    print("and yours? ");
    let second = Reader::stdin().line()?.unwrap();
    // This one is also there when stdin is something else.
    let terminal = Reader::open("/dev/tty")?;
    print("really? ");
    let third = terminal.line()?.unwrap();
    println(format("hello {} and {}: {}", [first, second, third]));
    Result::Ok(())
}
"""

# Both with other tasks, so that waiting is what the runtime of tasks does. They go on before each answer.
TASK_ASKS = ASKS.replace("mod std;", "mod std;\nuse std::task::Shared;").replace(
    '    print("name? ");',
    "    let ticks = Shared::new(0);\n    let own = ticks.clone();\n    async { loop { sleep_ms(1); own.set(own.get() + 1); } };\n"
    '    print("name? ");',
)
TASK_ASKS = re.sub(r"(    let (first|second|third) = .*\n)", r'\1    if ticks.get() == 0 { println("other tasks have waited for the \2 as well"); }\n    ticks.set(0);\n', TASK_ASKS)
TASK_THREADS = re.sub(r"\{ work\(arg\((\d)\)\); \}", r"{ let t = async { work(arg(\1 + 3)); }; work(arg(\1)); t.await; }", THREADS)

# Where there is no stdin, a file that is opened must not become it.
FILE = r"""mod std;
use std::io::Reader;
use std::result::{Maybe, Result};

fn main() -> Result<(), String> {
    let file = Reader::open(arg(1))?;
    println(Reader::stdin().line()?.is_no(), file.line()?.unwrap(), read_line() == "");
    Result::Ok(())
}
"""

CANCEL_READ = r"""mod std;
use std::io::Reader;
use std::result::Result;
use std::task::{CancelToken, Exit, Scope, ScopeOutcome, Shared, Task, cancel_token};

async fn wait_for_input(token: CancelToken, finished: Shared<i64>, chunk: bool) -> Result<(), String> {
    let input = Reader::stdin();
    let answer = if chunk { input.chunk(4096) } else { input.line() };
    match answer {
        Result::Err(e) => assert(e == "input cancelled" && token.is_cancelled(), "cancelled pending read"),
        Result::Ok(_) => assert(false, "a cancelled read consumed the line"),
    }
    finished.set(finished.get() + 1);
    Result::Ok(())
}

fn main() -> Result<(), String> {
    let finished = Shared::new(0);
    let cleanups = Shared::new(0);
    let mut scope = Scope::real();
    for i in 0..2 {
        let f = finished.clone();
        let c = cleanups.clone();
        let chunk = (i == 0) == (arg(1) == "chunk");
        scope.add_task(|t: CancelToken| -> Task<Result<(), String>> { wait_for_input(t, f.clone(), chunk) },
            || {}, |why: &Exit| { c.set(c.get() + 1); });
    }
    match scope.run_for(&cancel_token(), 150) {
        ScopeOutcome::TimedOut => {}
        _ => assert(false, "expected timeout"),
    }
    println("joined", finished.get(), cleanups.get());
    println(Reader::stdin().line()?.unwrap());
    Result::Ok(())
}
"""

# A scope gives up reading stdin while nothing is there. What comes then is for who reads next, also with
# another reader of the same pipe or terminal: one that begins later, or that waits already (`both`).
HANDOFF = r"""mod std;
use std::io::Reader;
use std::result::{Maybe, Result};
use std::task::{CancelToken, Exit, Scope, Task, attempt, cancel_token};

async fn work(token: CancelToken, how: String) -> Result<(), String> {
    let (chunk, apart) = (how == "chunk", how == "attempt");
    let read = || -> String {
        match if chunk { Reader::stdin().chunk(4096) } else { Reader::stdin().line() } {
            Result::Ok(_) => str_from("it has read"),
            Result::Err(e) => e,
        }
    };
    let said = if apart { attempt(read).unwrap() } else { read() };
    println(said, token.is_cancelled());
    Result::Ok(())
}

fn say(line: Maybe<String>) { println(match line { Maybe::Yes(x) => x, Maybe::No => str_from("the end") }); }

fn main() -> Result<(), String> {
    let how = str_from(arg(1));
    let path = str_from(arg(2));
    let both = arg(3) == "both";
    let mut scope = Scope::real();
    scope.add_task(|t: CancelToken| -> Task<Result<(), String>> { work(t, how.clone()) }, || {}, |why: &Exit| {});
    let next = Reader::open(path)?;
    let other = next.clone();
    let early = async { if both { sleep_ms(50); say(other.line().unwrap()); } };
    scope.run_for(&cancel_token(), 150);
    println("joined");
    early.await;
    if !both { say(next.line()?); }
    // And the first reader still has what comes after that.
    say(Reader::stdin().line()?);
    Result::Ok(())
}
"""

# What a worker runs in an `attempt` has to stop as well: at once, and also when the attempt begins later.
NESTED = r"""mod std;
use std::io::Reader;
use std::result::Result;
use std::task::{CancelToken, Exit, Scope, Task, attempt, cancel_token};

fn read() -> String { match Reader::stdin().line() { Result::Ok(_) => str_from("it has read"), Result::Err(e) => e } }

async fn work(token: CancelToken) -> Result<(), String> {
    println(attempt(|| -> String { attempt(|| -> String { read() }).unwrap() }).unwrap(), token.is_cancelled());
    println(attempt(|| -> String { read() }).unwrap());
    match attempt(|| -> String { read_line() }) {
        Result::Ok(_) => println("it has read"),
        Result::Err(e) => println(e.contains("input cancelled")),
    }
    println(attempt(|| -> i64 { 7 }).unwrap(), read());
    Result::Ok(())
}

fn main() -> Result<(), String> {
    let mut scope = Scope::real();
    scope.add_task(|t: CancelToken| -> Task<Result<(), String>> { work(t) }, || {}, |why: &Exit| { println("cleanup"); });
    scope.run_for(&cancel_token(), 100);
    println("joined");
    println(attempt(|| -> String { Reader::stdin().line().unwrap().unwrap() }).unwrap());
    Result::Ok(())
}
"""

# On a Mac the file with this name is the one that other programs have as their stdin.
NAMED = r"""mod std;
use std::io::Reader;
use std::result::Result;

fn main() -> Result<(), String> {
    let other = async { sleep_ms(1); 1 };
    println(Reader::open("/dev/stdin")?.line()?.unwrap(), other.await);
    Result::Ok(())
}
"""

ALL = 'fn main() { println(stdin_read_all().len()); }\n'
ONE = 'fn main() { println(read_line().len()); }\n'

# What is no UTF-8 elsewhere: the name of a file, a variable, and what `main` fails with.
NAMES = r"""mod std;
use std::result::Result;

fn main() -> Result<(), String> {
    let folder = env("SAANRU_FOLDER");
    assert(std::fs::read_dir(env("SAANRU_EMPTY"))?.len() == 0, "empty directory");
    let entries = std::fs::read_dir(folder)?;
    let separated = std::fs::read_dir(env("SAANRU_SEPARATE"))?;
    assert(separated.len() == 2 && separated.get(0) == "break" && separated.get(1) == "line", "two names");
    println(entries.len());
    for item in std::fs::read_dir(env("SAANRU_MANY"))? { println(item); }
    for name in entries { println(name, name.len(), file_size(format("{}/{}", [folder.clone(), name.clone()]))); }
    println(std::fs::read_dir(format("{}/missing", [folder.clone()])).is_err());
    Result::Err(format("{} {}", [env("SAANRU_ODD"), stdin_read_all()]))
}
"""

# What `benchmarks/packages/dates_log.snru` was, with all of the file in memory.
WHOLE = """mod std;
mod dates;
use std::result::Result;

fn main() -> Result<(), String> {
    let mut sundays = 0;
    for line in file_read(arg(1)).lines() {
        let t = dates::parse_time(line)?.add_ms(90 * dates::MINUTE);
        if t.date.weekday() == 7 { sundays += 1; }
        println(t.format("%d.%m.%Y %H:%M:%S"));
    }
    println(sundays);
    Result::Ok(())
}
"""

# Linux counts for a new process what the one had that starts it. So this small one does, and writes
# down the status, the nanoseconds and the most memory of the program.
STARTER = r"""
#define _DEFAULT_SOURCE
#include <stdio.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
int main(int argc, char** argv) {
    struct timespec a, b;
    struct rusage used;
    int status = 1;
    clock_gettime(CLOCK_MONOTONIC, &a);
    pid_t pid = fork();
    if (pid == 0) { execv(argv[2], argv + 2); _exit(127); }
    wait4(pid, &status, 0, &used);
    clock_gettime(CLOCK_MONOTONIC, &b);
    FILE* f = argc > 2 ? fopen(argv[1], "w") : NULL;
    if (!f) return 1;
    fprintf(f, "%d %lld %ld", status, (b.tv_sec - a.tv_sec) * 1000000000LL + b.tv_nsec - a.tv_nsec, used.ru_maxrss);
    return fclose(f) != 0;
}
"""

bad = 0
count = 0


def check(what, ok, more=""):
    global bad, count
    count += 1
    if not ok:
        bad += 1
        print(f"FAIL ({what})" + (f": {more}" if more else ""))


# ---------------------------------------------------------------- what the calls have to give


def valid(text):
    """How many bytes come before the first that are no UTF-8."""
    try:
        text.decode()
        return len(text)
    except UnicodeDecodeError as e:
        return e.start


def unfinished(text):
    """How many of the last bytes begin a character that goes on after them."""
    for k, byte in enumerate(reversed(text[-3:]), 1):
        if byte & 0xC0 != 0x80:
            size = next((n for first, n in ((0xF8, 1), (0xF0, 4), (0xE0, 3), (0xC0, 2)) if byte >= first), 1)
            return k if size > k else 0
    return 0


class Model:
    def __init__(self, data):
        self.data = data
        self.at = 0

    def line(self):
        """The next line and its end."""
        if self.at == len(self.data):
            return None
        end = self.data.find(b"\n", self.at)
        end = len(self.data) if end < 0 else end + 1
        line, self.at = self.data[self.at : end], end
        return line

    def chunk(self, most):
        if self.at == len(self.data):
            return None
        most = max(most, 1)
        part = self.data[self.at : self.at + most]
        # One character that is longer than that: all of it.
        while len(part) == most and unfinished(part) == most:
            most += 1
            part = self.data[self.at : self.at + most]
        if len(part) == most:
            part = part[: most - unfinished(part)]
        self.at += len(part)
        return part

    def run(self, calls):
        out = []
        shown = lambda what, b: out.append(b"%s %d %d %s\n" % (what, len(b), valid(b), b))
        while True:
            for call in calls:
                if call == "a":
                    shown(b"rest", self.data[self.at :])
                    return b"".join(out)
                if call == "r":
                    shown(b"line", (self.line() or b"").rstrip(b"\n").rstrip(b"\r"))
                    continue
                got = self.line() if call == "l" else self.chunk(int(call))
                if got is None:
                    return b"".join(out) + b"end\n"
                shown(b"text", re.sub(rb"\r?\n\Z", b"", got) if call == "l" else got)


# What is no UTF-8: bytes that begin nothing, characters that are cut off, and some that are none.
ODD = [b"\xff", b"\x80", b"\xbf\xbf", b"\xc3", b"\xe2\x82", b"\xf0\x9f\x98", b"\xc0\xaf", b"\xed\xa0\x80", b"\xf4\x90\x80\x80", b"\xf8\x88\x80\x80\x80"]


def content(r):
    """Text with all that makes a difference, and pieces around the size of the buffer."""
    kind = r.random()
    if kind < 0.05:
        return b""
    odd = ODD if r.random() < 0.5 else []
    letters = [c.encode() for c in "ab cé茶😀\0"] + odd
    parts = []
    for _ in range(r.randrange(1, 60)):
        x = r.random()
        if x < 0.35:
            parts.append(r.choice([b"\n", b"\n", b"\n\n", b"\r\n", b"\r", b"\r\r\n"]))
        elif x < 0.6:
            parts += r.choices(letters, k=r.randrange(1, 12))
        elif x < 0.97 or kind > 0.3:
            parts.append(b"x" * r.randrange(0, 200))
        else:
            parts.append(r.choice(letters) * (r.choice([65535, 65536, 65537, 131072, 21845, 16384]) + r.randrange(-3, 4)))
    return b"".join(parts)


def calls(r, stdin):
    kinds = ["l", "l", "l", lambda: str(r.randrange(0, 9)), lambda: str(r.choice([100, 1000, 65535, 65536, 65537, 100000]))]
    if stdin:
        kinds.append("r")
    all = [k if isinstance(k, str) else k() for k in r.choices(kinds, k=r.randrange(1, 6))]
    # Only these see the end.
    if all.count("r") == len(all):
        all.append("l")
    # Few calls for much.
    if all.count("l") + all.count("r") == 0:
        all.append("70000")
    if stdin and r.random() < 0.3:
        all += ["l"] * r.randrange(3) + ["a"]
    return all


def feed(pipe, data, r):
    """Writes in pieces of any size, some of them late."""
    at = 0
    try:
        while at < len(data):
            n = r.choice([1, 2, 7, 100, 4096, 65536, 100000])
            pipe.write(data[at : at + n])
            pipe.flush()
            at += n
            if r.random() < 0.02 or n < 100 and at < 500 and r.random() < 0.3:
                time.sleep(0.002)
        pipe.close()
    except BrokenPipeError:
        pass


# In the last one of these a `read` does not wait, but says that there is nothing.
WAYS = ["file", "stdin", "pipe", "fifo", "hasty pipe"]


def run_calls(command, data, way, asked, r, tmp):
    path = Path(tmp) / f"in{threading.get_ident()}.{way}"
    if way in ("file", "stdin"):
        path.write_bytes(data)
        with open(path if way == "stdin" else os.devnull, "rb") as f:
            return subprocess.run([*command, "-" if way == "stdin" else path, *asked], capture_output=True, stdin=f, timeout=120)
    if way == "fifo":
        if not path.exists():
            os.mkfifo(path)
        p = subprocess.Popen([*command, path, *asked], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        write = lambda: feed(open(path, "wb", buffering=0), data, r)
    else:
        away, home = os.pipe()
        os.set_blocking(away, way == "pipe")
        p = subprocess.Popen([*command, "-", *asked], stdin=away, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        os.close(away)
        write = lambda: feed(open(home, "wb", buffering=0), data, r)
    t = threading.Thread(target=write, daemon=True)
    t.start()
    late = threading.Timer(120, p.kill)
    late.start()
    out, err = p.stdout.read(), p.stderr.read()
    p.wait()
    late.cancel()
    t.join(10)
    return subprocess.CompletedProcess(command, p.returncode, out, err)


def random_calls(backends, runs, seed, tmp):
    def one(k):
        r = random.Random(seed + k)
        way = WAYS[k % 5]
        name, command = backends["calls"][k // 5 % 2]
        data, asked = content(r), calls(r, way not in ("file", "fifo"))
        p = run_calls(command, data, way, asked, r, tmp)
        want = Model(data).run(asked)
        if (p.returncode, p.stdout) == (0, want):
            return None
        kept = Path(tempfile.gettempdir()) / f"saanru_stream_{seed + k}.txt"
        kept.write_bytes(data)
        at = next((i for i, (a, b) in enumerate(zip(p.stdout, want)) if a != b), min(len(p.stdout), len(want)))
        return f"{name}, {way}, calls {' '.join(asked)}, input {kept}: status {p.returncode}, at byte {at} of the output {p.stdout[max(0, at - 60) : at + 60]!r} and not {want[max(0, at - 60) : at + 60]!r} {p.stderr[:200]!r}"

    with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        found = [x for x in pool.map(one, range(runs)) if x]
    for x in found[:3]:
        print("  " + x)
    check(f"{runs} random inputs", not found, f"{len(found)} differ")


# ---------------------------------------------------------------- while it waits


def talk(name, command):
    """The program answers each line before the next one is there."""
    p = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    late = threading.Timer(30, p.kill)
    late.start()
    answers = [p.stdout.readline().decode()]
    try:
        for line in ("one", "", "two\r", "three"):
            time.sleep(0.25)
            p.stdin.write(line.encode() + b"\n")
            p.stdin.flush()
            answers.append(p.stdout.readline().decode())
        p.stdin.write(b"last")
        p.stdin.close()
    except BrokenPipeError:
        pass
    answers.append(p.stdout.read().decode())
    p.wait()
    late.cancel()
    # The last one comes at once.
    want = ["ready\n", "one true\n", " true\n", "two true\n", "three true\n"]
    check(f"other tasks go on, {name}", answers[:5] == want and re.fullmatch(r"last (true|false)\nread_line true true\n", answers[5]), answers)


def steady(name, command):
    """Each line comes a little after it was asked for. That does not keep other tasks out."""
    p = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    late = threading.Timer(30, p.kill)
    late.start()
    p.stdout.readline()
    try:
        for _ in range(60):
            p.stdin.write(b"line\n")
            p.stdin.flush()
            time.sleep(0.005)
        p.stdin.close()
    except BrokenPipeError:
        pass
    ticks = p.stdout.read().decode().strip()
    p.wait()
    late.cancel()
    check(f"other tasks go on while lines come slowly, {name}", ticks.isdigit() and int(ticks) > 5, ticks)


def there(name, command):
    """Nobody else has a turn while there is something to read."""
    want = "other 0\nlines 2\nother 1\nother 2\n"
    tries = []
    # The interpreter cannot ask what is there. It takes for late what does not come within a moment,
    # and for once that can be the machine.
    while len(tries) < 3 and want not in tries:
        away, home = os.pipe()
        os.write(home, b"one\ntwo\n")
        os.close(home)
        tries.append(subprocess.run(command, stdin=away, capture_output=True, text=True, timeout=60).stdout)
        os.close(away)
    check(f"nobody has a turn while there is input, {name}", want in tries, tries)


def ask(name, command):
    """At a terminal the question is there before the answer."""
    try:
        import fcntl
        import pty
        import termios
    except ImportError:
        return
    home, away = pty.openpty()
    mode = termios.tcgetattr(away)
    mode[3] &= ~termios.ECHO
    termios.tcsetattr(away, termios.TCSANOW, mode)
    # The terminal is also that of `/dev/tty`.
    p = subprocess.Popen(command, stdin=away, stdout=away, close_fds=True, start_new_session=True, preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
    os.close(away)
    late = threading.Timer(30, p.kill)
    late.start()
    seen = b""

    def until(what):
        nonlocal seen
        part = b"."
        while part and what not in seen:
            part = os.read(home, 1000)
            seen += part

    try:
        for question, answer in (b"name? ", b"Ada"), (b"and yours? ", b"Saanru"), (b"really? ", b"yes"):
            until(question)
            time.sleep(0.1)
            os.write(home, answer + b"\n")
        until(b"yes\r\n")
    except OSError:
        # The program has ended.
        pass
    p.wait()
    late.cancel()
    os.close(home)
    check(f"a question at a terminal, {name}", seen == b"name? and yours? really? hello Ada and Saanru: yes\r\n", seen)


def inputs(name, command, tmp):
    fifo = Path(tmp) / f"{name}.fifo"
    os.mkfifo(fifo)
    p = subprocess.Popen([*command, fifo], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    late = threading.Timer(30, p.kill)
    late.start()
    p.stdin.write(b"half ")
    p.stdin.flush()
    seen = []

    def say(to, text, answers=1):
        to.write(text)
        to.flush()
        seen.extend(p.stdout.readline().decode() for _ in range(answers))

    try:
        # An end that also reads does not wait for the program, which may have stopped.
        with open(os.open(fifo, os.O_RDWR), "wb", buffering=0) as other:
            say(other, b"")
            say(p.stdin, b"of it\nand half ", 0)
            time.sleep(0.05)
            say(other, b"one\n", 2)
            time.sleep(0.05)
            say(p.stdin, b"of ", 0)
            time.sleep(0.05)
            say(other, b"two\nthr")
            say(p.stdin, b"another\nrest of all.", 2)
            say(other, b"ee\n")
        p.stdin.close()
    except BrokenPipeError:
        pass
    end, err = p.stdout.read().decode(), p.stderr.read().decode()
    p.wait()
    late.cancel()
    want = ["stopped true\n", "other one\n", "stdin half of it\n", "other two\n", "line and half of another\n", "chunk rest of all.\n", "other three\n"]
    check(f"two inputs, {name}", (p.returncode, seen, end) == (0, want, ""), f"{p.returncode} {seen} {end!r} {err!r}")


def left(name, command):
    """Another program goes on with the same stdin, and has to wait there as it did before."""
    p = subprocess.Popen(["/bin/sh", "-c", '"$@"; exec cat', "sh", *map(str, command)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    late = threading.Timer(30, p.kill)
    late.start()
    seen = []
    try:
        for line in b"one\n", b"two\n":
            time.sleep(0.1)
            p.stdin.write(line)
            p.stdin.flush()
            seen.append(p.stdout.readline())
        p.stdin.close()
    except BrokenPipeError:
        pass
    err = p.stderr.read()
    p.wait()
    late.cancel()
    check(f"what is left on stdin, {name}", seen == [b"one 1\n", b"two\n"], f"{seen} {err[:300]!r}")


def gone(name, command, ways, tmp):
    """The file is closed with its last reader. Then whoever writes to the pipe cannot."""
    for way, want in ways.items():
        fifo = Path(tmp) / f"{name}, {way}"
        os.mkfifo(fifo)
        p = subprocess.Popen([*command, fifo, way], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        late = threading.Timer(30, p.kill)
        late.start()
        to, seen = None, []
        while to is None and p.poll() is None:
            try:
                to = os.open(fifo, os.O_WRONLY | os.O_NONBLOCK)
            except OSError:
                # Nobody reads yet.
                time.sleep(0.002)

        def write(text):
            try:
                os.write(to, text)
                return "open"
            except BrokenPipeError:
                return "gone"

        if to is not None:
            write(b"half")
            for line in p.stdout:
                if line == b"look\n":
                    seen.append(write(b" a line"))
                    p.stdin.write(b"\n")
                    p.stdin.flush()
                else:
                    seen.append(line.decode().strip())
            os.close(to)
        _, err = p.communicate()
        late.cancel()
        check(f"when a file goes, {way}, {name}", (p.returncode, seen) == (0, want), f"{p.returncode} {seen} {err[:300]!r}")


def many(name, command, tmp):
    """A program may not have as many files open as this one opens, and nobody ever writes a line."""
    fifo = Path(tmp) / f"{name}, many"
    os.mkfifo(fifo)
    both = os.open(fifo, os.O_RDWR)
    try:
        p = subprocess.run([*command, fifo, "many"], capture_output=True, timeout=60, preexec_fn=lambda: resource.setrlimit(resource.RLIMIT_NOFILE, (64, 64)))
        check(f"300 files that go while a task reads, {name}", (p.returncode, p.stdout) == (0, b"300 times\n"), f"{p.returncode} {p.stdout!r} {p.stderr[:300]!r}")
    except subprocess.TimeoutExpired:
        check(f"300 files that go while a task reads, {name}", False, "it does not end")
    os.close(both)


def shared(name, command, seed):
    lines = [str(i).rjust(5000) for i in range(300)]
    data = ("\n".join(lines) + "\n").encode()
    r = random.Random(seed)
    away, home = os.pipe()
    # Half of a line, which has to be there for those who read after the one that had it.
    os.write(home, data[:3000])
    p = subprocess.Popen(command, stdin=away, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    os.close(away)
    late = threading.Timer(60, p.kill)
    late.start()
    stopped = [p.stdout.readline().decode() for _ in range(4)]

    def slow():
        with open(home, "wb", buffering=0) as f:
            for at in range(3000, len(data), 20011):
                try:
                    f.write(data[at : at + 20011])
                except BrokenPipeError:
                    return
                if r.random() < 0.3:
                    time.sleep(0.003)

    t = threading.Thread(target=slow)
    t.start()
    out, err = p.stdout.read().decode(), p.stderr.read().decode()
    p.wait()
    late.cancel()
    t.join()
    want = "true " * 10 + f"{len(lines)} {sum(range(len(lines)))}\n"
    check(f"tasks that share stdin, {name}", (p.returncode, stopped, out) == (0, ["false\n"] * 4, want), f"{p.returncode} {stopped} {out!r} {err!r}")


def threads(name, command, readers, tmp):
    n = 200_000
    data = "".join(f"{i}\n" for i in range(n)).encode()
    files = [Path(tmp) / f"reader{i}" for i in range(readers)]
    what = f"{readers} readers in threads that share stdin, {name}"
    try:
        p = subprocess.run([*command, *files], input=data, capture_output=True, timeout=60)
    except subprocess.TimeoutExpired:
        return check(what, False, "it does not end")
    found = [tuple(map(int, f.read_text().split())) for f in files] if p.returncode == 0 else []
    check(what, tuple(map(sum, zip(*found))) == (n, n * (n - 1) // 2), f"{p.returncode} {found} {p.stderr[:300]!r}")


def cancel_read(name, command):
    for prefix, first in ((b"", "line"), (b"pre", "line"), (b"pre", "chunk")):
        with subprocess.Popen([*command, first], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as p:
            try:
                p.stdin.write(prefix)
                p.stdin.flush()
                ready, _, _ = select.select([p.stdout], [], [], 10)
                joined = p.stdout.readline() if ready else b""
                rest, err = p.communicate(b"fix\n", timeout=10)
                check(f"cancel two readers with open stdin and {len(prefix)} buffered bytes, {first} first, {name}",
                      (joined, rest, err, p.returncode) == (b"joined 2 2\n", prefix + b"fix\n", b"", 0),
                      (joined, rest, err, p.returncode))
            finally:
                if p.poll() is None:
                    p.kill()
                    p.wait()


def handoff(name, command, tmp):
    """The writer is still there when the scope gives up."""
    def pipe():
        return os.pipe()

    def fifo():
        path = os.path.join(tmp, f"{name}.stdin")
        if not os.path.exists(path):
            os.mkfifo(path)
        home = os.open(path, os.O_RDWR)
        return os.open(path, os.O_RDONLY), home

    def terminal():
        import pty
        import termios
        home, away = pty.openpty()
        mode = termios.tcgetattr(away)
        mode[3] &= ~termios.ECHO
        mode[1] &= ~termios.OPOST
        termios.tcsetattr(away, termios.TCSANOW, mode)
        return away, home

    def own_terminal():
        import fcntl
        import termios
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)

    ways = [("a pipe", pipe, "/dev/stdin"), ("a FIFO", fifo, "/dev/stdin"), ("a FIFO by its name", fifo, os.path.join(tmp, f"{name}.stdin")),
            ("a terminal", terminal, "/dev/stdin"), ("a terminal by its name", terminal, "/dev/tty")]
    for what, make, path in ways:
        for how, when in ("line", "later"), ("chunk", "later"), ("attempt", "later"), ("line", "both"), ("line", "end"):
            # Whoever writes to a FIFO here reads it too, so it does not end.
            if when == "end" and "FIFO" in what:
                continue
            away, home = make()
            setup = {"start_new_session": True, "preexec_fn": own_terminal} if "terminal" in what else {}
            p = subprocess.Popen([*command, how, path, when], stdin=away, stdout=subprocess.PIPE, stderr=subprocess.PIPE, **setup)
            late = threading.Timer(20, p.kill)
            late.start()
            got = [p.stdout.readline(), p.stdout.readline()]
            time.sleep(0.05)
            sent, want = [b"one\n", b"two\n"], [b"one\n", b"two\n"]
            if when == "end":
                sent, want = ([b"\x04", b"two\n"], [b"the end\n", b"two\n"]) if "terminal" in what else ([None], [b"the end\n", b"the end\n"])
            for x in sent:
                try:
                    if x is None:
                        os.close(home)
                    else:
                        os.write(home, x)
                except OSError:
                    # The program is gone, and with it the terminal.
                    pass
                if x is sent[0]:
                    got.append(p.stdout.readline())
            got += [p.stdout.read(), p.stderr.read()]
            p.wait()
            late.cancel()
            os.close(away)
            if when != "end" or "terminal" in what:
                os.close(home)
            check(f"what comes after a cancelled read, {what}, {how}, {when}, {name}", got == [b"input cancelled true\n", b"joined\n", *want, b""], got)


def nested(name, command):
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as p:
        late = threading.Timer(20, p.kill)
        late.start()
        got = []
        while not got or got[-1] not in (b"joined\n", b""):
            got.append(p.stdout.readline())
        p.stdin.write(b"line\n")
        p.stdin.flush()
        got += [p.stdout.read(), p.stderr.read()]
        p.wait()
        late.cancel()
        want = [b"input cancelled true\n", b"input cancelled\n", b"true\n", b"7 input cancelled\n", b"cleanup\n", b"joined\n", b"line\n", b""]
        check(f"a cancelled read in an attempt, {name}", got == want, got)


def names(name, command, tmp):
    folder = Path(tmp) / f"{name}, names"
    folder.mkdir()
    empty = Path(tmp) / f"{name}, empty"
    empty.mkdir()
    separate = Path(tmp) / f"{name}, separated"
    separate.mkdir()
    for item in ("line", "break"):
        (separate / item).touch()
    many_entries = Path(tmp) / f"{name}, sorted"
    many_entries.mkdir()
    for i in reversed(range(1024)):
        (many_entries / f"entry{i:04}").touch()
    sorted_names = b"".join(item + b"\n" for item in sorted(os.listdir(os.fsencode(many_entries))))
    odd = b"caf\xe9 \x80"
    (folder / "line\nbreak").write_bytes(b"!")
    listed = b"line\nbreak 10 1\nplain 5 5\n"
    count = 2
    (folder / "plain").write_bytes(b"bytes")
    try:
        with open(os.path.join(os.fsencode(folder), odd), "wb") as f:
            f.write(b"four")
        listed = odd + b" 6 4\n" + listed
        count += 1
    except OSError:
        # A Mac has no such names.
        pass
    said = b"\xe2\x82 \xf0\x9f\x98\x80"
    p = subprocess.run(command, input=said, capture_output=True, timeout=60, env={**os.environb, b"SAANRU_FOLDER": os.fsencode(folder), b"SAANRU_EMPTY": os.fsencode(empty), b"SAANRU_MANY": os.fsencode(many_entries), b"SAANRU_SEPARATE": os.fsencode(separate), b"SAANRU_ODD": odd})
    check(f"names and errors that are no UTF-8, {name}", (p.returncode, p.stdout, p.stderr) == (1, str(count).encode() + b"\n" + sorted_names + listed + b"true\n", b"error: " + odd + b" " + said + b"\n"), p)


def without_input(backends):
    """A folder is an error, and a program without stdin gets nothing."""
    for what in ("all", "one", "calls"):
        seen = []
        for name, command in backends[what]:
            more = ["-", "l"] if what == "calls" else []
            with subprocess.Popen(["/bin/sh", "-c", 'exec "$@" < /', "sh", *map(str, command), *more], stdout=subprocess.PIPE, stderr=subprocess.PIPE) as p:
                out, err = p.communicate(timeout=60)
            closed = subprocess.run(["/bin/sh", "-c", 'exec "$@" <&-', "sh", *map(str, command), *more], capture_output=True, timeout=60)
            seen.append((p.returncode, out, b"cannot read stdin: Is a directory" in err, closed.returncode, closed.stdout))
        want = (1, b"", True, 0, b"end\n") if what == "calls" else (2, b"", True, 0, b"0\n")
        check(f"stdin that is none, {what}", seen == [want, want], seen)
    for name, command in backends["file"]:
        p = subprocess.run(["/bin/sh", "-c", 'exec "$@" <&-', "sh", *map(str, command), __file__], capture_output=True, timeout=60)
        check(f"a file without a stdin, {name}", (p.returncode, p.stdout) == (0, b"true #!/usr/bin/env python3 true\n"), p)


# ---------------------------------------------------------------- a log


def write_log(path, size):
    r = random.Random(5)
    n = 0
    with open(path, "w") as f:
        while n < size:
            part = "".join(
                f"{r.randrange(1990, 2060)}-{r.randrange(1, 13):02}-{r.randrange(1, 29):02}T{r.randrange(24):02}:{r.randrange(60):02}:{r.randrange(60):02}{r.choice(['Z', '+01:00', '-05:30', '+09:00'])}\n"
                for _ in range(1000)
            )
            f.write(part)
            n += len(part)


def log_in_python(path):
    out, sundays = [], 0
    with open(path) as f:
        for line in f:
            t = datetime.fromisoformat(line.rstrip("\n").replace("Z", "+00:00")).astimezone(timezone.utc) + timedelta(minutes=90)
            sundays += t.isoweekday() == 7
            out.append(t.strftime("%d.%m.%Y %H:%M:%S\n"))
    return "".join(out) + f"{sundays}\n"


def measured(starter, command, stdin, out):
    """The status, the seconds and the most memory in MB, with what it prints in `out`."""
    noted = out.with_suffix(".use")
    with open(out, "wb") as f:
        subprocess.run([starter, noted, *command], stdin=stdin, stdout=f, check=True)
    status, took, most = map(int, noted.read_text().split())
    return os.waitstatus_to_exitcode(status), took / 1e9, most / (1e6 if sys.platform == "darwin" else 1e3)


def logs(saanru, large, tmp):
    folder = Path(tmp) / "log"
    folder.mkdir()
    dates = ROOT / "registry-saanru/dates/0.2.0"
    (folder / "saanru.toml").write_text(f'[dependencies]\ndates = "{dates}"\n')
    shutil.copy(ROOT / "benchmarks/packages/dates_log.snru", folder / "reader.snru")
    (folder / "whole.snru").write_text(WHOLE)
    (folder / "starter.c").write_text(STARTER)
    starter = folder / "starter"
    subprocess.run([os.environ.get("CC") or "cc", "-O2", "-o", starter, starter.with_suffix(".c")], check=True)
    subprocess.run([saanru, "install"], cwd=folder, check=True, capture_output=True)
    for name in ("reader", "whole"):
        built = subprocess.run([saanru, "build", f"{name}.snru", "-o", name], cwd=folder, capture_output=True, text=True)
        if built.returncode:
            return check("the tool for logs", False, built.stderr)
    memory = {}
    for size in (1, large):
        log, seen, best = folder / f"{size}.log", {}, {}
        write_log(log, size << 20)
        for way in ("whole", "file", "stdin", "pipe"):
            out, tries = folder / f"{way}.out", []
            for _ in range(3):
                command, stdin, cat = [folder / "reader"], None, None
                if way in ("whole", "file"):
                    command = [folder / ("whole" if way == "whole" else "reader"), log]
                elif way == "stdin":
                    stdin = open(log, "rb")
                else:
                    cat = subprocess.Popen(["cat", log], stdout=subprocess.PIPE)
                    stdin = cat.stdout
                tries.append(measured(starter, command, stdin, out))
                if stdin:
                    stdin.close()
                if cat:
                    cat.wait()
            check(f"{size} MB, {way}: status", all(t[0] == 0 for t in tries), tries)
            seen[way], best[way] = out.read_bytes(), min(t[1] for t in tries)
            # Linux may give a program 2 MB at once for a page of it, now and then.
            memory[size, way] = min(t[2] for t in tries)
        check(f"{size} MB: the same as with the whole file", len(set(seen.values())) == 1)
        if size == 1:
            check("1 MB: the same as Python", seen["file"].decode() == log_in_python(log))
        print(f"  {size:4} MB  " + "   ".join(f"{way} {best[way] * 1000:.0f} ms, {memory[size, way]:.1f} MB" for way in seen))
        slowest = max(best[w] for w in ("file", "stdin", "pipe"))
        # Other programs may have the machine meanwhile, so this only finds what is far slower. The small
        # one is mostly the start of a process.
        if size > 1:
            check(f"{size} MB: not much slower than with the whole file", slowest < 3 * best["whole"] + 0.1, best)
    for way in ("file", "stdin", "pipe"):
        check(f"the same memory for {large} MB as for 1 MB, {way}", memory[large, way] < memory[1, way] + 1, memory)
    check(f"{large} MB are more than that", memory[large, "whole"] > large, memory)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("saanru")
    ap.add_argument("--runs", type=int, default=150)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--large", type=int, default=16, help="the size of the large log")
    ap.add_argument("--cc-flags", default="", help="more flags for the C compiler")
    args = ap.parse_args()
    saanru = os.path.abspath(args.saanru)
    with tempfile.TemporaryDirectory() as tmp:
        backends = {}
        programs = {"calls": CALLS, "waits": WAITS, "steady": STEADY, "there": THERE, "shared": SHARED, "inputs": INPUTS, "named": NAMED, "gives": GIVES, "stops": STOPS, "threads": THREADS, "task_threads": TASK_THREADS, "asks": ASKS, "task_asks": TASK_ASKS, "file": FILE, "all": ALL, "one": ONE, "names": NAMES, "cancel_read": CANCEL_READ, "handoff": HANDOFF, "nested": NESTED}
        for name, source in programs.items():
            file = Path(tmp) / f"{name}.snru"
            file.write_text(source)
            flags = ["--cc-flags", args.cc_flags] if args.cc_flags else []
            built = subprocess.run([saanru, "build", file, "-o", file.with_suffix(""), *flags], capture_output=True, text=True)
            if built.returncode:
                sys.exit(f"FAIL ({name} does not compile): {built.stderr}")
            backends[name] = [("native", [file.with_suffix("")]), ("interpreted", [saanru, "run", "--interp", file, "--"])]
        random_calls(backends, args.runs, args.seed, tmp)
        for name, command in backends["waits"]:
            talk(name, command)
        for name, command in backends["steady"]:
            steady(name, command)
        for name, command in backends["there"]:
            there(name, command)
        for name, command in backends["asks"]:
            ask(name, command)
        for name, command in backends["task_asks"]:
            ask(f"{name}, with a task", command)
        for name, command in backends["shared"]:
            shared(name, command, args.seed)
        for name, command in backends["inputs"]:
            inputs(name, command, tmp)
        for name, command in backends["named"]:
            left(name, command)
        for name, command in backends["gives"]:
            gone(name, command, GIVEN, tmp)
        for name, command in backends["stops"]:
            gone(f"{name}, with tasks", command, STOPPED, tmp)
            many(name, command, tmp)
        for name, command in backends["threads"]:
            threads(name, command, 3, tmp)
        for name, command in backends["task_threads"]:
            threads(name, command, 6, tmp)
        for name, command in backends["names"]:
            names(name, command, tmp)
        for name, command in backends["cancel_read"]:
            cancel_read(name, command)
        for name, command in backends["handoff"]:
            handoff(name, command, tmp)
        for name, command in backends["nested"]:
            nested(name, command)
        without_input(backends)
        if not args.cc_flags:
            logs(saanru, args.large, tmp)
    print(f"streams: {count - bad} of {count} checks passed")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
