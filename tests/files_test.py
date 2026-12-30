#!/usr/bin/env python3
"""`std::dirs`, `std::settings`, and how `std::fs` writes files: what Python sees of them afterwards.

Each program runs interpreted and as native code, in a home folder of its own. This looks at the rights of what they
make, and at what is left when a program ends in the middle of `save`: killed at each step, by a disk that is full, and at
any moment. Settings are compared with what `json` of Python reads and writes, also from files that are no JSON.

usage: python3 -B tests/files_test.py [KRAIT] [--runs N] [--seed S]
"""
import argparse
import json
import os
import random
import resource
import signal
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAC = sys.platform == "darwin"
CONFIG = "Library/Application Support" if MAC else ".config"
failed = 0


def expect(what, want, got):
    global failed
    if want != got:
        failed += 1
        print(f"FAIL ({what}): it is\n  {str(got)[:1500]}\nand should be\n  {str(want)[:1500]}")


HEAD = """mod std;
use std::result::{Maybe, Result};
use std::vec::Vec;
fn path(r: Result<String, String>) { match r { Result::Ok(p) => println(p), Result::Err(why) => println("ERR", why) } }
fn done(r: Result<(), String>) { match r { Result::Ok(_) => println("ok"), Result::Err(why) => println("ERR", why) } }
"""
DIRS = HEAD + """fn main() {
    let app = arg(1);
    path(std::dirs::data(app)); path(std::dirs::cache(app)); path(std::dirs::config(app));
    path(std::dirs::music()); path(std::dirs::downloads());
}
"""
WRITES = HEAD + """fn main() {
    done(std::fs::replace("old", "new")); done(std::fs::replace("fresh", "new")); done(std::fs::replace("link", "new")); done(std::fs::replace("lost", "new"));
    done(std::fs::replace_private("mine", "new")); done(std::fs::replace_private("open", "new"));
    done(std::fs::copy("tool", "tool2")); done(std::fs::copy("tool", "old2")); done(std::fs::copy("big", "big2"));
    done(std::fs::create_dirs("a/b")); done(std::fs::create_private_dirs("p/q/r")); done(std::fs::create_private_dirs("a/z"));
    done(std::fs::rename("a/b", "a/c")); println(std::fs::modified("dated"), std::fs::modified("before"));
    done(std::fs::copy("secret", "x")); done(std::fs::replace("shut/x", "x")); path(std::fs::read("secret"));
}
"""
# Reads the settings of many programs, says what is in them, and writes them again with something new.
SETTINGS = HEAD + r"""
fn main() {
    for i in 0..str_parse_int(arg(1)) {
        let mut s = std::settings::open(format("case{}", [int_to_str(i)]));
        println("=", s.problem != "", s.names.len());
        for name in ["a", "b", "c"] {
            match s.get(name) { Maybe::Yes(t) => println("text", std::json::quote(t.replace("\0", "<0>"))), Maybe::No => println("no text") }
            match s.get_int(name) { Maybe::Yes(n) => println("int", n), Maybe::No => println("no int") }
            match s.get_float(name) { Maybe::Yes(x) => println("float", float_shortest(x)), Maybe::No => println("no float") }
            match s.get_bool(name) { Maybe::Yes(b) => println("bool", b), Maybe::No => println("no bool") }
            match s.get_list(name) { Maybe::Yes(l) => println("list", l.len(), std::json::quote(l.join("|").replace("\0", "<0>"))), Maybe::No => println("no list") }
        }
        s.set("new \"one\"\n", format("\0{}\t\\\"é😀", [str_from(arg(2))]));
        s.set_int("least", -9223372036854775807 - 1);
        s.set_float("small", 1.5e-7);
        s.set_float("none", 1.0 / 0.0);
        s.set_bool("b", false);
        let mut l: Vec<String> = Vec::new();
        s.set_list("nothing", &l);
        l.push(str_from("x\ny")); l.push(str_from(""));
        s.set_list("list", &l);
        s.remove("c");
        s.remove("not there");
        done(s.save());
    }
}
"""
SAVES = HEAD + """fn main() {
    let mut s = std::settings::open("App");
    let first = s.get_int("n").unwrap_or(0);
    let sign = str_from(if first % 2 == 0 { "x" } else { "y" });
    let mut long = sign;
    while long.len() < str_parse_int(arg(1)) { long = str_concat(long.clone(), long); }
    for n in 1..str_parse_int(arg(2)) + 1 { s.set_int("n", first + n); s.set("long", long); done(s.save()); }
}
"""
# Native code that ends at a step of `krait_disk_put`: all of it calls this in place of one function of C.
DIES = "extern int raise(int);\nint krait_dies(void) { return raise(9); }\n"


class Backend:
    def __init__(self, krait, tmp, name, is_native, flags=()):
        self.krait, self.tmp, self.name, self.is_native, self.flags = krait, tmp, name, is_native, list(flags)

    def command(self, program, name):
        source = self.tmp / f"{name}.kr"
        source.write_text(program)
        if not self.is_native:
            return [self.krait, "run", "--interp", source, "--"]
        out = self.tmp / f"{name}-{self.name}"
        built = subprocess.run([self.krait, "build", source, "-o", out, *self.flags], capture_output=True, text=True)
        if built.returncode:
            sys.exit(built.stderr)
        return [out]


def home(tmp):
    return Path(tempfile.mkdtemp(dir=tmp)).resolve()


def run(command, at, env=None, **more):
    """`env` without a value takes the variable away."""
    keep = {k: v for k, v in os.environ.items() if not k.startswith("XDG_")}
    keep.setdefault("KRAIT_CACHE", str(Path.home() / ".cache/krait"))
    all = {**keep, "HOME": str(at), **(env or {})}
    return subprocess.run(command, cwd=at, env={k: v for k, v in all.items() if v is not None}, capture_output=True, text=True, errors="surrogateescape", **more)


def rights(path):
    return oct(stat.S_IMODE(os.stat(path).st_mode))


def dirs(b, tmp):
    command = b.command(DIRS, "dirs")
    at = home(tmp)
    r = run(command + ["My App"], at)
    want = ["Library/Application Support/My App", "Library/Caches/My App", "Library/Application Support/My App"] if MAC else [".local/share/My App", ".cache/My App", ".config/My App"]
    expect(f"{b.name}: folders", [f"{at}/{p}" for p in want + ["Music", "Downloads"]], r.stdout.splitlines())
    expect(f"{b.name}: their rights", {"0o700"}, {rights(p) for p in at.rglob("*")})
    expect(f"{b.name}: folders of the user are not made", False, (at / "Music").exists())
    r = run(command + ["../x"], at)
    expect(f"{b.name}: a name that leads elsewhere", ["ERR `../x` is no name for a folder"] * 3, r.stdout.splitlines()[:3])
    r = run(command + ["x"], at, {"HOME": None})
    expect(f"{b.name}: no home", ["ERR there is no home folder: HOME is not set"] * 5, r.stdout.splitlines())
    (at / "file").write_text("")
    r = run(command + ["x"], at, {"HOME": str(at / "file")})
    expect(f"{b.name}: a home that is a file", True, r.stdout.startswith("ERR cannot make the folder") and "Not a directory" in r.stdout)
    if MAC:
        return
    at = home(tmp)
    (at / "conf").mkdir(mode=0o755)
    (at / "conf/user-dirs.dirs").write_text('# comment\nXDG_MUSIC_DIR="$HOME/Musík \\"alt\\" \\\\ \\$x"\n  XDG_DOWNLOAD_DIR="/data/down"  \nXDG_MUSIC="no"\n')
    r = run(command + ["App"], at, {"XDG_CONFIG_HOME": f"{at}/conf", "XDG_DATA_HOME": "not/whole", "XDG_CACHE_HOME": f"{at}/c/d"})
    expect(f"{b.name}: folders that the user has set", [f"{at}/.local/share/App", f"{at}/c/d/App", f"{at}/conf/App", f'{at}/Musík "alt" \\ $x', "/data/down"], r.stdout.splitlines())
    expect(f"{b.name}: a folder that was there keeps its rights", ("0o755", "0o700"), (rights(at / "conf"), rights(at / "conf/App")))


def writes(b, tmp):
    command = b.command(WRITES, "writes")
    at = home(tmp)
    big = random.Random(1).randbytes(3_000_001)
    for name, mode, data in [("old", 0o640, b"old"), ("old2", 0o604, b"old"), ("open", 0o644, b"old"), ("aim", 0o600, b"old"), ("tool", 0o755, b"tool"), ("big", 0o600, big), ("dated", 0o600, b""), ("before", 0o600, b""), ("secret", 0, b"")]:
        (at / name).write_bytes(data)
        (at / name).chmod(mode)
    (at / "link").symlink_to("aim")
    (at / "lost").symlink_to("nowhere")
    (at / "shut").mkdir(mode=0o500)
    os.utime(at / "dated", ns=(0, 1_700_000_000_123_999_999))
    os.utime(at / "before", ns=(0, -1_500_000_001))
    r = run(command, at, preexec_fn=lambda: os.umask(0o027))
    is_root = os.geteuid() == 0
    said = r.stdout.splitlines()
    expect(f"{b.name}: writing", (["ok"] * 13 + ["1700000000123 -1501"]), said[:14])
    if not is_root:
        expect(f"{b.name}: what is not allowed", ["ERR cannot copy secret to x: Permission denied (os error 13)", "ERR cannot write shut/x: Permission denied (os error 13)", "ERR cannot read secret: Permission denied (os error 13)"], said[14:])
    expect(f"{b.name}: contents", [b"new"] * 6 + [b"tool"] * 2 + [True], [(at / n).read_bytes() for n in ("old", "fresh", "aim", "lost", "mine", "open", "tool2", "old2")] + [(at / "big2").read_bytes() == big])
    expect(f"{b.name}: a link still leads there", (True, "aim"), ((at / "link").is_symlink(), os.readlink(at / "link")))
    expect(f"{b.name}: rights", ["0o640", "0o640", "0o600", "0o600", "0o600", "0o750", "0o604", "0o600"], [rights(at / n) for n in ("old", "fresh", "aim", "mine", "open", "tool2", "old2", "big2")])
    expect(f"{b.name}: rights of folders", ["0o750", "0o750", "0o700", "0o700", "0o700", "0o700"], [rights(at / n) for n in ("a", "a/c", "p", "p/q", "p/q/r", "a/z")])
    expect(f"{b.name}: nothing is left", [], [p.name for p in at.rglob(".krait*")])
    (at / "shut").chmod(0o700)


def made_up(r, deep=0):
    kind = r.randrange(9 if deep < 3 else 7)
    if kind < 3:
        return "".join(r.choice(["a", "\"", "\\", "\n", "\0", "\x1f", "é", "😀", "/", " ", "\u2028", "}"]) for _ in range(r.randrange(6)))
    if kind == 3:
        return r.choice([0, -1, 7, 2**63 - 1, -2**63, 2**63, 10**30, r.randrange(-10**6, 10**6)])
    if kind == 4:
        return r.choice([0.5, -1.25e-9, 1e300, 3.0, r.uniform(-1e3, 1e3)])
    if kind < 7:
        return r.choice([True, False, None])
    if kind == 7:
        return [made_up(r, deep + r.randrange(1, 3)) if r.random() < 0.5 else "t" for _ in range(r.randrange(4))]
    return {r.choice("abcdé"): made_up(r, deep + 1) for _ in range(r.randrange(4))}


def spoiled(r, data):
    data = bytearray(data)
    for _ in range(r.randrange(1, 3)):
        at = r.randrange(len(data))
        what = r.randrange(3)
        if what == 0:
            del data[at]
        elif what == 1:
            data.insert(at, r.choice(b'{}[]",:\\u0eE-+.1 \x01t'))
        else:
            data[at] = r.choice(b'{}[]",:\\u0eE-+.1 \x01t')
    return bytes(data)


def strict(data):
    """What Python reads, or None where it is no object or not of JSON."""
    def no(x):
        raise ValueError(x)
    try:
        # Half of a sign, and what is no UTF-8, is no text that can be compared.
        found = json.loads(data.decode("utf-8", "surrogateescape"), parse_constant=no)
        json.dumps(found, ensure_ascii=False).encode("utf-8")
    except UnicodeEncodeError:
        return "half"
    except (ValueError, RecursionError):
        return None
    return found if isinstance(found, dict) else None


def seen(found, words):
    """The lines that the program has to say about these. `words` are the numbers as they are written."""
    out = [f"= {str(found is None).lower()} {len(found or {})}"]
    quote = lambda s: '"' + s.replace("\0", "<0>").replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n").replace("\t", "\\t").replace("\r", "\\r") + '"'
    for name in "abc":
        v = (found or {}).get(name)
        is_number = isinstance(v, (int, float)) and not isinstance(v, bool)
        written = (words or {}).get(name)
        text = v if isinstance(v, str) else str(v).lower() if isinstance(v, bool) else written if is_number else None
        out.append("no text" if text is None else "text " + quote(text))
        is_int = is_number and written.lstrip("-").isdigit() and -2**63 <= int(written) < 2**63
        out.append(f"int {int(written)}" if is_int else "no int")
        out.append(("float", float(written)) if is_number else "no float")
        out.append(f"bool {text}" if isinstance(v, bool) else "no bool")
        is_list = isinstance(v, list) and all(isinstance(x, str) for x in v)
        out.append(f"list {len(v)} {quote('|'.join(v))}" if is_list else "no list")
    return out


def same(want, got):
    if isinstance(want, tuple):
        return got.startswith("float ") and float(got[6:]) == want[1]
    return want == got


NEW = {'new "one"\n': "\0\x01\x1f\t\\\"é😀", "least": -2**63, "small": 1.5e-7, "none": None, "b": False, "nothing": [], "list": ["x\ny", ""]}


def settings(b, tmp, runs, seed):
    command = b.command(SETTINGS, "settings")
    at = home(tmp)
    r = random.Random(seed)
    cases = []
    for i in range(runs):
        value = {name: made_up(r) for name in r.sample(["a", "b", "c", "d \"", "é"], r.randrange(6))}
        data = json.dumps(value, ensure_ascii=r.random() < 0.5, indent=r.choice([None, 1]), separators=r.choice([None, (",", ":")])).encode()
        if r.random() < 0.5:
            data = spoiled(r, data)
        if i == 0:
            data = b'{"a": ' + b"[" * 5000 + b"]" * 5000 + b"}"
        if i == 1:
            data = b'{"a": "\\ud83d\\ude00\\/\\b\\u00e9", "a": 2, "b": "\\u0041"}'
        folder = at / CONFIG / f"case{i}"
        folder.mkdir(parents=True)
        (folder / "settings.json").write_bytes(data)
        cases.append((folder, data))
    ran = run(command + [str(runs), "\x01\x1f"], at)
    expect(f"{b.name}: status", (0, ""), (ran.returncode, ran.stderr))
    parts = ran.stdout.split("\n= ")
    parts = [("" if i == 0 else "= ") + p for i, p in enumerate(parts)]
    for (folder, data), part in zip(cases, parts):
        # An empty file has no settings, as if there was none.
        found = strict(data or b"{}") if data.count(b"[") < 4000 else None
        lines = part.rstrip("\n").split("\n")
        what = f"{b.name}, seed {seed}: {data[:300]!r}"
        if found == "half":
            expect(what, "ok", lines[-1])
            continue
        words = json.loads(data or b"{}", parse_int=str, parse_float=str) if found is not None else None
        want = seen(found, words) + ["ok"]
        if len(want) != len(lines) or not all(map(same, want, lines)):
            expect(what, want, lines)
        after = {**(found or {}), **NEW}
        after.pop("c", None)
        expect(what + " after `save`", after, strict((folder / "settings.json").read_bytes()))
        expect(what + " put aside", None if found is not None else data, (folder / "settings.json.broken").read_bytes() if (folder / "settings.json.broken").exists() else None)
        expect(what + " rights", "0o600", rights(folder / "settings.json"))
    expect(f"{b.name}: cases", len(cases), len(parts))


def whole(what, at, least, size):
    """The settings are those of one `save`, and not from before the one with this number."""
    data = (at / CONFIG / "App/settings.json").read_bytes()
    found = strict(data)
    good = found is not None and len(set(found["long"])) == 1 and len(found["long"]) == size and found["n"] >= least
    expect(what, True, good or f"{len(data)} bytes: {data[:60]!r}")
    return found["n"] if good else least


def crashes(krait, backends, tmp):
    for b in backends:
        size = 1 << (20 if b.is_native else 18)
        command = b.command(SAVES, "saves")
        at = home(tmp)
        expect(f"{b.name}: the first save", "ok\n", run(command + [str(size), "1"], at).stdout)
        file = at / CONFIG / "App/settings.json"
        before = file.read_bytes()
        # The disk takes only a part of it: the system ends the program there, or tells it.
        for how, status in ((signal.SIG_DFL, -signal.SIGXFSZ), (signal.SIG_IGN, 0)):
            def less():
                signal.signal(signal.SIGXFSZ, how)
                resource.setrlimit(resource.RLIMIT_FSIZE, (size // 2, size // 2))
                resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
            r = run(command + [str(size), "1"], at, preexec_fn=less)
            expect(f"{b.name}: a write that ends in the middle", (status, True), (r.returncode, file.read_bytes() == before))
            if not status:
                expect(f"{b.name}: what it says", True, "ERR cannot write" in r.stdout and "File too large" in r.stdout)
                expect(f"{b.name}: nothing of it is left", 1, len(list(file.parent.glob(".krait*"))))
        # At any moment.
        at_least = 1
        for _ in range(25):
            env = {k: v for k, v in os.environ.items() if not k.startswith("XDG_")}
            p = subprocess.Popen(command + [str(size), "100000"], env={**env, "HOME": str(at)}, stdout=subprocess.DEVNULL)
            was, until = file.stat().st_ino, time.monotonic() + 30
            while file.stat().st_ino == was and time.monotonic() < until:
                time.sleep(0.001)
            time.sleep(random.random() * 0.05)
            p.kill()
            p.wait()
            at_least = whole(f"{b.name}: killed at any moment", at, at_least, size)
        expect(f"{b.name}: it wrote meanwhile", True, at_least > 1)
    (tmp / "dies.c").write_text(DIES)
    # After each step of it: the file is made, written, on the disk, and has its new name.
    for step in ("open", "write", "fcntl" if MAC else "fsync", "close", "rename"):
        b = Backend(krait, tmp, f"dies-{step}", True, ["--cc-flags", f"-U_FORTIFY_SOURCE -D{step}=krait_dies {tmp / 'dies.c'}"])
        at = home(tmp)
        folder = at / CONFIG / "App"
        folder.mkdir(parents=True)
        old = b'{"n": 1, "long": "zz"}'
        (folder / "settings.json").write_bytes(old)
        r = run(b.command(SAVES, "saves") + ["1024", "1"], at)
        expect(f"killed at `{step}`", (-signal.SIGKILL, old), (r.returncode, (folder / "settings.json").read_bytes()))


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("krait", nargs="?", default=str(ROOT / "target/release/krait"))
    ask.add_argument("--runs", type=int, default=150)
    ask.add_argument("--seed", type=int, default=1)
    args = ask.parse_args()
    krait = os.path.abspath(args.krait)
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        backends = [Backend(krait, tmp, "native", True), Backend(krait, tmp, "interpreted", False)]
        for b in backends:
            dirs(b, tmp)
            writes(b, tmp)
            settings(b, tmp, args.runs, args.seed)
        crashes(krait, backends, tmp)
    print(f"files: {args.runs} settings, seed {args.seed}; {failed} wrong")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
