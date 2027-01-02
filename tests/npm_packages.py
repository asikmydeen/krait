#!/usr/bin/env python3
"""Install an offline npm fixture, restore its lock and call it inside a native Saanru executable."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


SAANRU = Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/saanru").resolve()
PACKAGE = "@saanru-tests/interop"
SOURCE = r'''mod std;
use std::result::Result;

extern fn getpid() -> i32;

fn fails(member: str, args: str, expected: str) -> bool {
    match std::node::call("@saanru-tests/interop", member, args) {
        Result::Ok(_) => false,
        Result::Err(msg) => msg.contains(expected),
    }
}

fn main() -> Result<(), String> {
    let pid = std::node::call("@saanru-tests/interop", "pid", "[]")?;
    assert(str_eq(pid, int_to_str(getpid() as i64)), "expected in-process Node");
    println(std::node::call("@saanru-tests/interop", "", "[{\"x\":\"it's あ\"}]")?);
    println(std::node::call("@saanru-tests/interop", "counter.add", "[2]")?);
    println(std::node::call("@saanru-tests/interop", "counter.add", "[3]")?);
    assert(fails("bad", "[]", "fixture threw"), "exception");
    assert(fails("badNul", "[]", "left\\0right"), "whole exception message");
    assert(fails("pid", "{}", "JSON array"), "invalid argument list");
    assert(fails("pid", "oops", "SyntaxError"), "malformed JSON");
    assert(fails("absent", "[]", "not callable"), "unknown export");
    assert(str_eq(std::node::call("@saanru-tests/interop", "promise", "[]")?, "42"), "async export");
    assert(str_eq(std::node::call("@saanru-tests/interop", "timer", "[]")?, "43"), "timer");
    assert(str_eq(std::node::call("@saanru-tests/interop", "tick", "[]")?, "44"), "nextTick");
    assert(fails("rejection", "[]", "rejected"), "rejected promise");
    assert(fails("pending", "[]", "never settles"), "pending promise");
    assert(fails("pid\0bad", "[]", "not callable"), "embedded zero in name");
    assert(fails("pid", "[]\0", "SyntaxError"), "embedded zero in arguments");
    assert(fails("nonFinite", "[]", "JSON value"), "non-finite result");
    assert(fails("noValue", "[]", "JSON value"), "undefined");
    assert(str_eq(std::node::call("@saanru-tests/interop/esm", "", "[20,22]")?, "42"), "import-only ES module");
    assert(str_eq(std::node::call("@saanru-tests/interop/await", "name", "[]")?, "43"), "top-level await");
    println("before");
    println(std::node::call("@saanru-tests/interop", "write", "[]")?);
    println("after");
    Result::Ok(())
}
'''
MODULE = '''function echo(arg) { return arg; }
module.exports = Object.assign(echo, {
  pid() { return process.pid; },
  counter: { value: 0, add(n) { return this.value += n; } },
  bad() { throw Error('fixture threw'); },
  badNul() { throw Error('left' + String.fromCharCode(0) + 'right'); },
  write() { console.log('from Node'); process.stdout.write('x'.repeat(262144) + String.fromCharCode(10)); return 'y'.repeat(262144); },
  async promise() { return 42; },
  timer() { return new Promise(resolve => setTimeout(() => resolve(43), 2)); },
  tick() { return new Promise(resolve => process.nextTick(() => resolve(44))); },
  async rejection() { throw new Error('rejected'); },
  pending() { return new Promise(() => {}); },
  nonFinite() { return [NaN]; },
  noValue() {},
});
'''

def run(args, cwd, env, *, check=True):
    result = subprocess.run(args, cwd=cwd, env=env, text=True, capture_output=True, timeout=600)
    if check and result.returncode:
        raise AssertionError(f"{args} exited {result.returncode}\n{result.stdout}{result.stderr}")
    return result


def main():
    with tempfile.TemporaryDirectory(prefix="saanru npm ") as temp:
        work = Path(temp).resolve()
        project = work / "project with spaces"
        fixture = work / "npm fixture"
        fixture.mkdir()
        exports = {".": "./index.cjs", "./esm": {"import": "./esm.mjs"}, "./await": "./await.mjs"}
        (fixture / "package.json").write_text(json.dumps({"name": PACKAGE, "version": "1.0.0", "exports": exports}))
        (fixture / "index.cjs").write_text(MODULE)
        (fixture / "esm.mjs").write_text("export default (a, b) => a + b;")
        (fixture / "await.mjs").write_text("const n = await new Promise(r => setTimeout(() => r(43), 2)); export const name = () => n;")
        env = dict(os.environ, npm_config_offline="true", npm_config_cache=str(work / "npm cache"))
        run([SAANRU, "new", project], work, env)
        source = project / "src"
        run([SAANRU, "install", "npm", "../../npm fixture"], source, env)
        npm = project / "interop/npm"
        assert PACKAGE in json.loads((npm / "package.json").read_text())["dependencies"]
        lock = (npm / "package-lock.json").read_bytes()
        shutil.rmtree(npm / "node_modules")
        run([SAANRU, "install", "npm"], source, env)
        assert (npm / "package-lock.json").read_bytes() == lock
        (source / "main.snru").write_text(SOURCE)
        exe = work / "program"
        run([SAANRU, "build", "-o", exe], source, env)
        want = '{"x":"it\'s あ"}\n2\n5\nbefore\nfrom Node\n' + 'x' * 262144 + '\n"' + 'y' * 262144 + '"\nafter\n'
        for cmd in ([exe], [SAANRU, "run", source / "main.snru"]):
            out = run(cmd, work, env).stdout
            assert out == want, (cmd, len(out), out[:45], out[-45:])
        interp = run([SAANRU, "run", "--interp", source / "main.snru"], work, env, check=False)
        assert interp.returncode == 2 and "the interpreter has no JavaScript" in interp.stderr, interp
    print("npm install, lock restore and in-process Node exports and promises passed")


if __name__ == "__main__":
    main()
