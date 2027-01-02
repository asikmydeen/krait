#!/usr/bin/env python3
"""Packages: `saanru install`, `remove`, `update`, `search` and `publish`, and programs that
use them, also of what they need of npm, PyPI and crates.io. Registries are folders and bare
git repositories in a temporary folder, a small server on this computer is npm, and folders
are the other two. So it needs `git` and no network; without npm, Cargo or Python's venv it
says what it leaves out. registry_test.py [SAANRU]"""
import base64
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import urllib.parse
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

SAANRU = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/saanru")
# Names with spaces and other letters, as people have them.
TMP = Path(tempfile.mkdtemp(prefix="saanru régistry ")).resolve()
ENV = {k: v for k, v in os.environ.items() if not k.startswith(("SAANRU_", "GIT_"))}
ENV.update(
    SAANRU_CACHE=str(TMP / "the cache"),
    GIT_CONFIG_GLOBAL=str(TMP / "gitconfig"),
    GIT_CONFIG_NOSYSTEM="1",
    # Should a test ask for the default registry, it fails at once.
    GIT_ALLOW_PROTOCOL="file",
)
failures = []
checks = 0


def expect(what, want, got):
    global checks
    checks += 1
    if want != got:
        failures.append(f"{what}\n    want {want!r}\n    got  {got!r}")


def has(what, part, got):
    expect(f"{what}: has {part!r}", part, part if part in got else got)


def saanru(cwd, *args, **env):
    r = subprocess.run([SAANRU, *args], cwd=cwd, capture_output=True, text=True, stdin=subprocess.DEVNULL, env={k: v for k, v in {**ENV, **env}.items() if v is not None}, timeout=900)
    return r.returncode, r.stdout, r.stderr


def ok(what, want, cwd, *args, **env):
    expect(what, (0, want, ""), saanru(cwd, *args, **env))


def fails(what, parts, cwd, *args, **env):
    """Exit status 1, a message with all of `parts`, and the project as it was."""
    before = state(cwd)
    status, out, err = saanru(cwd, *args, **env)
    expect(what, (1, ""), (status, out))
    for part in parts if isinstance(parts, list) else [parts]:
        has(what, part, err)
    expect(what + ": manifest and lock are as they were", before, state(cwd))


def state(project):
    return [p.read_bytes() if p.exists() else None for p in (project / "saanru.toml", project / "packages.lock")]


def git(cwd, *args, **more):
    env = {k: v for k, v in ENV.items() if k != "GIT_ALLOW_PROTOCOL"}
    r = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, env=env, **more)
    if r.returncode:
        raise OSError(f"git {args}: {r.stderr}")
    return r.stdout.strip()


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def package(dir, name, version, source, deps="", **files):
    about = f'[package]\nname = "{name}"\nversion = "{version}"\ndescription = "The package {name}"\nlicense = "MIT"\n'
    write(dir / "saanru.toml", about + (f"\n[dependencies]\n{deps}\n" if deps else ""))
    write(dir / "src/lib.snru", source)
    for path, text in files.items():
        write(dir / path, text)
    return dir


def put(registry, name, version, source=None, deps=""):
    """A version in a registry, of which `NAME::version()` says which one it is."""
    number = int("".join(f"{int(n):02}" for n in version.split("-")[0].split(".")))
    return package(registry / name / version, name, version, source or f"fn version() -> i64 {{ {number} }}\n", deps)


def project(name, deps, main, registry=None):
    dir = TMP / "projects" / name
    text = f'# {name}\n[package]\nname = "app"\nversion = "0.1.0"\n\n[dependencies]\n{deps}\n'
    write(dir / "saanru.toml", text + (f'\n[registry]\nurl = "{registry}"\n' if registry else ""))
    write(dir / "src/main.snru", main)
    return dir


def locked(project):
    """What the lock has, as {name: version}."""
    return dict(re.findall(r'name = "(.*)"\nversion = "(.*)"', (project / "packages.lock").read_text()))


def show(*names):
    """A program that prints the versions of packages."""
    return "".join(f"mod {n};\n" for n in names) + "fn main() {\n" + "".join(f"    println({n}::version());\n" for n in names) + "}\n"


def diagnostics(path, text):
    """What an editor that has `text` in the file hears about it."""
    said = {"method": "textDocument/didOpen", "params": {"textDocument": {"uri": f"file://{path}", "text": text}}}
    messages = "".join(f"Content-Length: {len(m.encode())}\r\n\r\n{m}" for m in (json.dumps({"jsonrpc": "2.0", **m}) for m in (said, {"method": "exit"})))
    r = subprocess.run([SAANRU, "lsp"], input=messages.encode(), capture_output=True, env=ENV, timeout=600)
    for part in r.stdout.decode().split("Content-Length: ")[1:]:
        answer = json.loads(part.split("\r\n\r\n", 1)[1])
        if answer.get("method") == "textDocument/publishDiagnostics":
            return answer["params"]["diagnostics"]
    return r


def tree_hash(dir):
    h = hashlib.sha256()
    for path in sorted(str(p.relative_to(dir)) for p in dir.rglob("*") if p.is_file()):
        data = (dir / path).read_bytes()
        h.update(path.encode() + b"\0%d\0" % len(data) + data)
    return h.hexdigest()


def requirements():
    """Which version a requirement gets."""
    reg = TMP / "reg versions"
    for v in ("0.1.0", "0.1.5", "0.2.0", "1.0.0", "1.2.0", "1.2.3", "1.3.0", "1.5.0", "2.0.0-rc.1"):
        put(reg, "v", v)
    for i, (requirement, version) in enumerate({
        "1.2": "1.5.0", "^1.2.1": "1.5.0", "0.1": "0.1.5", "=1.2.0": "1.2.0", "~1.2": "1.2.3", ">=1.2, <1.5": "1.3.0",
        "*": "1.5.0", "<1": "0.2.0", "2.0.0-rc.1": "2.0.0-rc.1", ">=2.0.0-alpha, <3": "2.0.0-rc.1",
    }.items()):
        p = project(f"requirement {i}", f'v = "{requirement}"', show("v"), "../../reg versions")
        ok(f"install v {requirement}", f"installed v {version}\n", p, "install")
        expect(f"v {requirement} in the lock", {"v": version}, locked(p))
    p = project("requirement none", 'v = "2"', show("v"), "../../reg versions")
    fails("a prerelease that nobody named", ["no version of `v` fits `2`, which saanru.toml asks for", "2.0.0-rc.1, 1.5.0"], p, "install")
    write(p / "saanru.toml", '[dependencies]\nv = "1.x"\n')
    fails("no requirement", "error: saanru.toml:2: `1.x` is no requirement", p, "install")
    write(p / "saanru.toml", '[dependencies]\nvv = "1"\n[registry]\nurl = "../../reg versions"\n')
    fails("a name that is close", "there is no package `vv` in ../../reg versions; did you mean `v`?", p, "install")


def forms(bare):
    """Each way to write a dependency, and what `saanru install X` makes of the manifest."""
    reg = TMP / "reg forms"
    put(reg, "router", "1.2.0")
    put(reg, "json", "0.3.0")
    lib = package(TMP / "a folder/near", "near", "0.4.0", "mod json;\nfn version() -> i64 { json::version() + 1 }\n", 'json = "0.3"')
    url = f"file://{bare}"
    deps = f'router = "1.2"\nalias = {{ package = "json", version = "^0.3" }}\nnear = "../../a folder/near"\nsame = {{ path = "../../a folder/near" }}\n'
    deps += f'tagged = {{ git = "{url}", tag = "v1" }}\n'
    names = ["router", "alias", "near", "same", "tagged"]
    p = project("forms", deps, show(*names), "../../reg forms")
    status, out, err = saanru(p, "check", "src/main.snru")
    expect("check before install", (1, ""), (status, out))
    has("check before install", "error[E_LOAD]: `router` is not installed; run `saanru install`\n  --> " + str(p / "saanru.toml") + ":7:1", err)
    ok("install all forms", "installed json 0.3.0\nadded near 0.4.0 from ../../a folder/near\ninstalled router 1.2.0\ninstalled tagged 1.0.0\n", p, "install")
    want = "10200\n300\n301\n301\n10000\n"
    for args in (["run"], ["run", "--interp"], ["run", "src/main.snru"]):
        ok(f"{args} with all forms", want, p, *args)
    expect("build with all forms", (0, "built app\n"), saanru(p, "build")[:2])
    expect("the program that was built", want, subprocess.run([p / "app"], capture_output=True, text=True).stdout)
    expect("check with all forms", 0, saanru(p, "check")[0])
    # Paths and commits of the lock, and the hash as the documentation describes it.
    lock = (p / "packages.lock").read_text()
    has("the lock", 'path = "../../a folder/near"\n', lock)
    has("the lock", f'git = "{url}"\ntag = "v1"\ncommit = "{git(bare, "rev-parse", "v1^{commit}")}"\n', lock)
    has("the lock", f'registry = "../../reg forms"\nsha256 = "{tree_hash(reg / "router/1.2.0")}"\n', lock)
    expect("nothing for git to see in .saanru", "", git(p, "init", "-q") + git(p, "status", "--porcelain", "--", ".saanru"))
    ok("install again", "nothing to do, 4 package(s) in use\n", p, "install")
    expect("the same lock", lock, (p / "packages.lock").read_text())

    # Added by the command. Comments and order stay.
    p = project("added", "# ours\nzero = \"../../a folder/near\"   # first", "fn main() {}\n", "../../reg forms")
    os.makedirs(p / "src/deep")
    ok("install NAME", "added near 0.4.0 from ../../a folder/near\ninstalled json 0.3.0\ninstalled router 1.2.0\n".replace(
        "added near 0.4.0 from ../../a folder/near\ninstalled json 0.3.0\n", "installed json 0.3.0\nadded near 0.4.0 from ../../a folder/near\n"),
        p / "src/deep", "install", "router")
    ok("install NAME@REQUIREMENT", "nothing to do, 3 package(s) in use\n", p, "install", "json@>=0.3, <1")
    ok("install FOLDER", "nothing to do, 3 package(s) in use\n", p / "src", "install", "../../../a folder/near")
    ok("install GIT#TAG", "installed tagged 1.0.0\n", p, "install", url + "#v1")
    want = f'''# added
[package]
name = "app"
version = "0.1.0"

[dependencies]
# ours
zero = "../../a folder/near"   # first
router = "1.2.0"
json = ">=0.3, <1"
near = "../../a folder/near"
tagged = {{ git = "{url}", tag = "v1" }}

[registry]
url = "../../reg forms"
'''
    expect("the manifest after four installs", want, (p / "saanru.toml").read_text())
    has("install GIT", "updated tagged 1.0.0 to 2.0.0\n", saanru(p, "install", url)[1])
    has("install GIT, the manifest", f'tagged = {{ git = "{url}" }}\n', (p / "saanru.toml").read_text())
    has("install BARE#BRANCH", "updated tagged 2.0.0 to 1.5.0", saanru(p, "install", str(bare) + "#next")[1])
    has("install BARE#BRANCH, the manifest", 'tagged = { git = "../../bare/tagged.git", branch = "next" }', (p / "saanru.toml").read_text())
    commit = git(bare, "rev-parse", "v1^{commit}")
    for text in (commit, commit[:9]):
        has(f"install GIT#{text}", 'tagged 1.', saanru(p, "install", f"{url}#{text}")[1] + "tagged 1.")
        expect(f"install GIT#{text}", "1.0.0", locked(p)["tagged"])
    ok("install a name that is there", "nothing to do, 4 package(s) in use\n", p, "install", "router")
    fails("install a tag that is not there", "has no tag or branch `v9`", p, "install", url + "#v9")
    fails("install a folder that is not there", "there is no folder ../nowhere", p, "install", "../nowhere")
    fails("install a repository that is not there", "nowhere.git", p, "install", f"file://{TMP}/nowhere.git")
    fails("install a program as an address", "transport 'ext' not allowed", p, "install", "ext::sh -c touch% pwned", GIT_ALLOW_PROTOCOL=None)
    for name in ("npm", "cargo", "std", "fn", "My-Lib"):
        fails(f"install {name}", f"`{name}` ", p, "install", name)

    # `saanru remove`.
    ok("remove", "removed tagged 1.0.0\n", p / "src", "remove", "tagged")
    ok("remove one that another still needs", "nothing to do, 3 package(s) in use\n", p, "remove", "json")
    fails("remove it again", "saanru.toml has no dependency `json`; another package needs it", p, "remove", "json")
    fails("remove a typo", "saanru.toml has no dependency `ruoter`; did you mean `router`?", p, "remove", "ruoter")
    expect("what is installed", ["json-0.3.0", "router-1.2.0"], sorted(d.name for d in (p / ".saanru/packages").iterdir() if d.is_dir()))


def diamond():
    """Two packages share a third: its types are the same type, whoever names it."""
    reg = TMP / "reg diamond"
    put(reg, "shape", "1.0.0", """mod std;
mod inner;
trait Area { fn area(&self) -> i64; fn twice(&self) -> i64 { double(self.area()) } }
struct Square { side: i64 }
enum Kind { Small, Large(i64) }
fn double(n: i64) -> i64 { n * 2 }
fn helper() -> i64 { inner::seven() }
impl Area for Square { fn area(&self) -> i64 { self.side * self.side } }
fn total<T: Area>(x: &T) -> i64 { x.area() }
fn names() -> std::vec::Vec<String> { let mut v = std::vec::empty<String>(); v.push(str_from("shape")); v }
""")
    write(reg / "shape/1.0.0/src/inner.snru", "fn seven() -> i64 { 7 }\n")
    # One declares `mod std;`, the other names the type by an import.
    put(reg, "maker", "1.0.0", "mod shape;\nfn make(side: i64) -> shape::Square { shape::Square { side: side } }\nfn helper() -> i64 { 1 }\n", 'shape = "1"')
    put(reg, "reader", "1.0.0", """mod std;
mod figure;
use figure::Square;
use figure::Kind;
struct Circle { r: i64 }
impl figure::Area for Circle { fn area(&self) -> i64 { 3 * self.r * self.r } }
fn read(s: &Square) -> i64 { s.side + figure::total(s) }
fn kind(s: &Square) -> Kind { if s.side > 3 { Kind::Large(s.side) } else { Kind::Small } }
fn list(v: std::vec::Vec<String>) -> i64 { v.len() }
fn helper() -> i64 { figure::helper() * 10 }
""", 'figure = { package = "shape", version = "1.0" }')
    main = """mod maker;
mod std;
mod reader;
mod shape;
mod parts;
// Another trait of this name, and functions that the packages have too.
trait Area { fn size(&self) -> i64; }
struct Room { n: i64 }
impl Area for Room { fn size(&self) -> i64 { self.n } }
fn helper() -> i64 { 1000 }
fn double(n: i64) -> i64 { n * 1000 }
fn look(a: &dyn shape::Area) -> i64 { a.twice() }

fn main() {
    let s = maker::make(4);
    println(reader::read(&s));
    match reader::kind(&s) { shape::Kind::Large(n) => println(n), shape::Kind::Small => println(0) }
    println(reader::list(shape::names()));
    println(look(&s), look(&reader::Circle { r: 1 }), shape::total(&reader::Circle { r: 1 }));
    println(helper(), maker::helper(), reader::helper(), parts::both(&s), Room { n: 5 }.size());
}

fn test_types() { assert(reader::read(&maker::make(2)) == 6, "read"); }
"""
    p = project("diamond", 'maker = "1"\nreader = "1"\nshape = "1"', main, "../../reg diamond")
    write(p / "src/parts.snru", "mod shape;\nmod std;\nfn both(s: &shape::Square) -> i64 { let mut v = std::vec::empty<i64>(); v.push(s.side); v[0] }\n")
    ok("install a diamond", "installed maker 1.0.0\ninstalled reader 1.0.0\ninstalled shape 1.0.0\n", p, "install")
    want = "20\n4\n1\n32 6 3\n1000 1 70 4 5\n"
    for args in (["run"], ["run", "--interp"]):
        ok(f"{args} of a diamond", want, p, *args)
    for args in (["test"], ["test", "--interp"]):
        ok(f"{args} with packages", "test test_types ... ok\n1 test(s), 0 failed\n", p, *args)
    ok("from another folder", want, TMP, "run", str(p / "src/main.snru"))
    expect("saanru fmt", 0, saanru(p, "fmt", "src/main.snru")[0])
    expect("saanru lsp", [], diagnostics(p / "src/main.snru", main))
    expect("saanru lsp, with a mistake", ["unresolved path `maker::mak`"], [d["message"].split(";")[0] for d in diagnostics(p / "src/main.snru", main.replace("maker::make(4)", "maker::mak(4)"))])
    expect("saanru lock", 0, saanru(p, "lock")[0])
    sources = [s["path"] for s in json.loads((p / "saanru.lock").read_text())["sources"]]
    for path in (".saanru/packages/shape-1.0.0/src/inner.snru", ".saanru/packages/maker-1.0.0/src/lib.snru", "src/parts.snru", "<saanru>/std/vec.snru"):
        expect(f"saanru lock has {path}", 1, sources.count(path))
    expect("saanru lock --verify", 0, saanru(p, "lock", "--verify")[0])

    # A package cannot reach what the program has.
    put(reg, "lost", "1.0.0", "mod more;\nfn own() -> i64 { 3 }\nfn f() -> i64 { more::g() + helper() }\n")
    write(reg / "lost/1.0.0/src/more.snru", "fn g() -> i64 { own() }\n")
    put(reg, "nosy", "1.0.0", "mod parts;\nfn f() -> i64 { 1 }\n")
    put(reg, "sly", "1.0.0", "fn f() -> i64 { maker::helper() }\n")
    for name, message in (("lost", "unresolved name `helper`"), ("nosy", "cannot find module `parts`"), ("sly", "unresolved path `maker::helper`")):
        q = project(name, f'{name} = "1"\nmaker = "1"', f"mod maker;\nmod parts;\nmod {name};\nfn helper() -> i64 {{ 1 }}\nfn main() {{ println({name}::f()); }}\n", "../../reg diamond")
        write(q / "parts.snru", "fn both() {}\n")
        expect(f"install {name}", 0, saanru(q, "install")[0])
        status, _, err = saanru(q, "check")
        expect(f"check {name}", 1, status)
        has(f"check {name}", message, err)
        has(f"check {name} names the file", f"--> {q}/.saanru/packages/{name}-1.0.0/src/lib.snru:", err)
    # A file of a package sees what is at the top of it, as when the package is checked alone.
    lost = TMP / "projects/lost/.saanru/packages/lost-1.0.0/src/lib.snru"
    write(lost, lost.read_text().replace(" + helper()", ""))
    ok("without that name", "3\n", TMP / "projects/lost", "run")

    # A module of the program with the name of a package that only a package uses.
    q = project("same name", 'maker = "1"', "mod maker;\nmod shape;\nfn main() { println(shape::own(), maker::make(3).side); }\n", "../../reg diamond")
    write(q / "src/shape.snru", "struct Square { edge: i64 }\nfn own() -> i64 { Square { edge: 9 }.edge }\n")
    expect("install, same name", 0, saanru(q, "install")[0])
    for args in (["run"], ["run", "--interp"]):
        ok(f"{args}, same name", "9 3\n", q, *args)
    status, out, _ = saanru(q, "check", "--json", str(q / ".saanru/packages/maker-1.0.0/src/lib.snru"), "--lib")
    expect("a file of an installed package", 0, status)


def choices():
    """Conflicts that another choice solves, those that none does, and what changes."""
    reg = TMP / "reg choices"
    put(reg, "c", "1.0.0")
    put(reg, "c", "1.4.0")
    put(reg, "c", "2.0.0")
    put(reg, "a", "1.0.0", deps='c = "1"')
    put(reg, "a", "1.1.0", deps='c = "2"')
    put(reg, "b", "1.0.0", deps='c = "1"')
    p = project("backtrack", 'a = "1"\nb = "1"', "fn main() {}\n", "../../reg choices")
    ok("the newest `a` does not fit `b`", "installed a 1.0.0\ninstalled b 1.0.0\ninstalled c 1.4.0\n", p, "install")
    before = state(p)
    fails("no solution", ["no version of `c` suits everybody:", "`a` 1.1.0 asks for `2`", "`b` 1.0.0 asks for `1`", "2.0.0, 1.4.0, 1.0.0"], p, "install", "a@1.1")
    fails("no solution, with the project", ["saanru.toml asks for `2`", "`b` 1.0.0 asks for `1`"], p, "install", "c@2")
    fails("a folder of the same name", ["saanru.toml asks for the one from ../../folders/c", "`c` in saanru.toml is 3.0.0"], p, "install", str(package(TMP / "folders/c", "c", "3.0.0", "\n")))
    expect("still installed", (before, 0), (state(p), saanru(p, "check")[0]))
    ok("a folder that everybody can use", "updated c 1.4.0 to 1.9.0\n", p, "install", str(package(TMP / "folders/c", "c", "1.9.0", "\n")))
    expect("check with it", 0, saanru(p, "check")[0])
    ok("back to the registry", "updated c 1.9.0 to 1.4.0\n", p, "install", "c@1")

    # The lock keeps what is there, until `update`.
    put(reg, "b", "1.1.0", deps='c = "=1.5.0"')
    put(reg, "c", "1.5.0")
    before = state(p)
    ok("a newer version changes nothing", "nothing to do, 3 package(s) in use\n", p, "install")
    expect("the same bytes", before, state(p))
    ok("update NAME", "updated c 1.4.0 to 1.5.0\n", p, "update", "c")
    ok("update", "updated b 1.0.0 to 1.1.0\n", p, "update")
    ok("update again", "nothing to do, 3 package(s) in use\n", p, "update")
    fails("update a typo", "this project uses no package `bb`; did you mean `b`?", p, "update", "bb")

    # A version that was taken back stays where it is in a lock, and nobody else gets it.
    (reg / "c/1.5.0/yanked").touch()
    (reg / "b/1.1.0/yanked").touch()
    shutil.rmtree(p / ".saanru")
    ok("yanked, and in the lock", "installed a 1.0.0\ninstalled b 1.1.0\ninstalled c 1.5.0\n", p, "install")
    q = project("yanked", 'b = "1"', "fn main() {}\n", "../../reg choices")
    ok("yanked, and not in the lock", "installed b 1.0.0\ninstalled c 1.4.0\n", q, "install")
    fails("only yanked ones", ["saanru.toml asks for `=1.5.0`", "1.5.0 (yanked)"], q, "install", "c@=1.5.0")
    ok("update away from yanked", "updated b 1.1.0 to 1.0.0\nupdated c 1.5.0 to 1.4.0\n", p, "update")

    # A lock that does not fit the manifest any more.
    text = (p / "saanru.toml").read_text()
    write(p / "saanru.toml", text.replace('c = "1"', 'c = "=1.0.0"'))
    status, _, err = saanru(p, "run")
    expect("run with another manifest", 1, status)
    has("run with another manifest", "error[E_LOAD]: `c` 1.4.0 is in packages.lock, and `=1.0.0` is wanted here; run `saanru install`", err)
    ok("install for the new manifest", "updated c 1.4.0 to 1.0.0\n", p, "install")
    write(p / "packages.lock", "<<<<<<< HEAD\n")
    fails("a lock with a conflict", ["packages.lock: line 1:", "delete it and run `saanru install`"], p, "install")
    os.remove(p / "packages.lock")
    write(p / "saanru.toml", "[package\n")
    for args in (["check"], ["check", "src/main.snru"], ["install"]):
        status, _, err = saanru(p, *args)
        expect(f"{args} with a broken manifest", (1, True), (status, "a section begins with `[name]`" in err and "saanru.toml:1" in err))


def restore(bare):
    """From the lock alone; from the cache without a network; and never something else."""
    reg = TMP / "reg restore"
    put(reg, "one", "1.0.0")
    p = project("restore", f'one = "1"\ntagged = {{ git = "file://{bare}", branch = "next" }}', show("one", "tagged"), "../../reg restore")
    fetched = "installed one 1.0.0\ninstalled tagged 1.5.0\n"
    ok("install", fetched, p, "install")
    lock = state(p)
    shutil.rmtree(p / ".saanru")
    # `check` and `run` do not even ask git.
    write(TMP / "fake/git", "#!/bin/sh\ntouch \"$FAKE_WAS_HERE\"\nexit 1\n")
    (TMP / "fake/git").chmod(0o755)
    fake = {"PATH": f"{TMP / 'fake'}:{ENV['PATH']}", "FAKE_WAS_HERE": str(TMP / "git was called")}
    for args in (["check"], ["run"], ["build"], ["test"]):
        status, _, err = saanru(p, *args, **fake)
        expect(f"{args} without .saanru", (1, True), (status, "`one` 1.0.0 is not installed; run `saanru install`" in err))
    moved = bare.with_name("moved.git")
    bare.rename(moved)
    try:
        ok("restore without the repository", fetched, p, "install", SAANRU_OFFLINE="1")
        expect("the lock is the same", lock, state(p))
        for args in (["check"], ["run"], ["build"], ["test"]):
            expect(f"{args} with packages", 0, saanru(p, *args, **fake)[0])
        expect("nobody called git", False, (TMP / "git was called").exists())
        fails("offline, and not in the cache", "nothing may be fetched; leave out `--offline`", p, "install", "--offline", f"file://{bare}#v1")
        shutil.move(ENV["SAANRU_CACHE"], TMP / "cache away")
        ok("nothing is missing, so nobody is asked", "nothing to do, 2 package(s) in use\n", p, "install", "--offline")
        shutil.rmtree(p / ".saanru/packages/tagged-1.5.0")
        fails("offline without the cache", "is not in the cache", p, "install", "--offline")
    finally:
        moved.rename(bare)
        if (TMP / "cache away").exists():
            shutil.rmtree(ENV["SAANRU_CACHE"], ignore_errors=True)
            shutil.move(TMP / "cache away", ENV["SAANRU_CACHE"])
    ok("only what is missing", "installed tagged 1.5.0\n", p, "install")
    # Somebody edited an installed package.
    write(p / ".saanru/packages/one-1.0.0/src/lib.snru", "fn version() -> i64 { 666 }\n")
    ok("a changed copy is replaced", "installed one 1.0.0\n", p, "install")
    ok("and is right again", "10000\n10500\n", p, "run")
    no_git = {"PATH": "/nonexistent"}
    shutil.rmtree(p / ".saanru")
    fails("without git", "there is no `git` on the PATH, and it fetches the packages; install", p, "install", **no_git)
    # Somebody changed a published version.
    write(reg / "one/1.0.0/src/lib.snru", "fn version() -> i64 { 666 }\n")
    fails("a changed registry", ["`one` 1.0.0 in ../../reg restore is not what packages.lock has", "`saanru update one`"], p, "install")
    expect("nothing of it is installed", False, (p / ".saanru/packages/one-1.0.0").exists())
    ok("update takes it", fetched, p, "update", "one")
    shutil.rmtree(p / ".saanru")
    # SAANRU_REGISTRY can be a copy of the registry; the hash says that it is the same.
    shutil.move(reg, TMP / "reg copy")
    fails("the registry has gone", "there is no folder ../../reg restore", p, "install")
    lock = state(p)
    ok("from a copy", fetched, p, "install", SAANRU_REGISTRY=str(TMP / "reg copy"))
    expect("the lock is the same", lock, state(p))
    # A branch that moves on under the same version.
    work = TMP / "work/tagged"
    git(work, "checkout", "-q", "next")
    write(work / "src/lib.snru", "fn version() -> i64 { 10501 }\n")
    git(work, "commit", "-qam", "more")
    git(work, "push", "-q", str(bare), "next")
    ok("a branch does not move by itself", "nothing to do, 2 package(s) in use\n", p, "install")
    commit = git(work, "rev-parse", "HEAD")
    ok("update a branch", f"updated tagged 1.5.0 to commit {commit}\n", p, "update", "tagged")
    ok("and it is the new one", "666\n10501\n", p, "run")
    shutil.move(p / ".saanru/packages/tagged-1.5.0.sha256", TMP / "seal")
    expect("a copy of another commit is not taken", 1, saanru(p, "check")[0])


def attacks():
    """What a registry, a repository and a lock may not do."""
    reg = TMP / "reg attacks"
    secret = TMP / "secret.snru"
    write(secret, "fn version() -> i64 { 1 }\n")
    folder = put(reg, "link", "1.0.0")
    (folder / "src/more.snru").symlink_to(secret)
    folder = put(reg, "manifest", "1.0.0")
    (folder / "saanru.toml").rename(TMP / "elsewhere.toml")
    (folder / "saanru.toml").symlink_to(TMP / "elsewhere.toml")
    (reg / "whole").symlink_to(reg / "link")
    put(reg, "folder", "1.0.0")
    (reg / "folder/1.1.0").symlink_to(TMP / "folders/c")
    put(reg, "large", "1.0.0")
    with open(reg / "large/1.0.0/src/data.bin", "wb") as f:
        f.truncate(21 * 1024 * 1024)
    put(reg, "out", "1.0.0", deps='x = "../../../../secret"')
    package(reg / "other/1.0.0", "router", "1.0.0", "\n")
    package(reg / "wrong/1.0.0", "wrong", "../../../evil", "\n")
    for name, message in {
        "link": "`src/more.snru` is a symbolic link", "manifest": "it has no `saanru.toml`", "whole": "is a symbolic link", "folder": "is a symbolic link",
        "large": "larger than 20 MB", "out": "`x` comes from a folder outside of the package", "other": "its `saanru.toml` is of `router` 1.0.0",
        "wrong": "its `saanru.toml` is of `wrong` ../../../evil",
    }.items():
        p = project(f"attack {name}", "", "fn main() {}\n", "../../reg attacks")
        fails(f"attack: {name}", message, p, "install", name)
        expect(f"attack: {name} left nothing", [], [d.name for d in (p / ".saanru/packages").iterdir() if d.is_dir()])

    # In git a tree can have what no file system here would take.
    def tree(entries):
        text = "".join(f"{mode} {kind} {id}\t{name}\0" for mode, kind, id, name in entries)
        return git(bare, "mktree", "-z", input=text)

    bare = TMP / "bare/attacks.git"
    git(TMP, "init", "-q", "--bare", "-b", "main", str(bare))
    blob = lambda text: git(bare, "hash-object", "-w", "--stdin", input=text)
    lib = blob("fn version() -> i64 { 1 }\n")
    versions = []
    for name, src in {
        "twins": [("100644", "blob", lib, "LIB.snru"), ("100644", "blob", lib, "lib.snru")],
        "link": [("120000", "blob", blob("/etc/passwd"), "lib.snru")],
        "back": [("100644", "blob", lib, "a\\..\\b.snru"), ("100644", "blob", lib, "lib.snru")],
        "module": [("100644", "blob", lib, "lib.snru"), ("160000", "commit", "1" * 40, "sub")],
        "good": [("100644", "blob", lib, "lib.snru"), ("120000", "blob", blob("/etc/passwd"), ".hidden")],
    }.items():
        about = blob(f'[package]\nname = "{name}"\nversion = "1.0.0"\ndescription = "d\x1b[31m"\nlicense = "MIT"\n')
        package_tree = tree([("100644", "blob", about, "saanru.toml"), ("040000", "tree", tree(src), "src")])
        versions.append(("040000", "tree", tree([("040000", "tree", package_tree, "1.0.0")]), name))
    # git writes such a tree, and refuses to check it out.
    up = tree([("100644", "blob", lib, "x")])
    commit = git(bare, "commit-tree", "-m", "x", tree([("040000", "tree", tree(sorted(versions, key=lambda v: v[3])), "deep"), ("040000", "tree", up, "up")]))
    git(bare, "update-ref", "refs/heads/main", commit)
    for name, message in {
        "twins": "`src/LIB.snru` and `src/lib.snru` differ only by case", "link": "`src/lib.snru` is a symbolic link", "back": "is not a path inside of a package",
        "module": "`src/sub` is a symbolic link or a repository of its own",
    }.items():
        p = project(f"git attack {name}", "", "fn main() {}\n", f"../../bare/attacks.git#deep")
        fails(f"git attack: {name}", message, p, "install", name)
    p = project("git attack good", "", show("good"), f"../../bare/attacks.git#deep")
    ok("a good package next to them", "installed good 1.0.0\n", p, "install", "good")
    expect("without the hidden link", ["lib.snru", "saanru.toml", "src"], sorted(f.name for f in (p / ".saanru/packages/good-1.0.0").rglob("*")))
    ok("no colors from a description", "good  1.0.0  d [31m\n", p, "search", "good")
    fails("a folder that is not there", ["no folder `registry` in", "attacks.git", "no package was published there yet"], p, "search", SAANRU_REGISTRY=f"{bare}#registry")
    ok("a folder without packages, as before the first one", f"no package in {bare}#deep/good/1.0.0/src\n", p, "search", SAANRU_REGISTRY=f"{bare}#deep/good/1.0.0/src")
    fails("a folder that leads out", "is not a path inside of a package", p, "search", SAANRU_REGISTRY=f"{bare}#../x")

    # A lock is as foreign as a package.
    for old, new in (('name = "good"', 'name = "../../good"'), ('version = "1.0.0"', 'version = "../../1"')):
        text = (p / "packages.lock").read_text()
        write(p / "packages.lock", text.replace(old, new))
        fails(f"a lock with {new}", "cannot read", p, "install")
        expect(f"check with {new}", 1, saanru(p, "check")[0])
        write(p / "packages.lock", text)


def publishing():
    """To a folder and to a git repository, twice, and what goes along."""
    p = package(TMP / "work/mine", "mine", "1.0.0", "mod part;\nmod dep;\nfn version() -> i64 { part::n() + dep::version() }\n", 'dep = "1"', **{
        "src/part.snru": "fn n() -> i64 { 5 }\n", "README.md": "# mine\n", "LICENSE": "MIT\n", "examples/use.snru": "fn main() {}\n", "tests/t.snru": "fn test_a() {}\n",
        "interop/js/package.json": "{}\n", "interop/js/node_modules/x/index.js": "x\n", "interop/rust/target/debug/x": "x\n", "notes.txt": "mine\n",
        "src/.secret": "x\n", ".env": "TOKEN=1\n", "src/generated.snru": "fn g() {}\n", ".gitignore": "generated.snru\n",
    })
    (p / "src/linked.snru").symlink_to(p / "src/part.snru")
    reg = TMP / "reg publish"
    put(reg, "dep", "1.0.0")
    env = {"SAANRU_REGISTRY": str(reg)}
    fails("publish before install", "the package has errors", p, "publish", **env)
    ok("install for publish", "installed dep 1.0.0\n", p, "install", **env)
    want = ["LICENSE", "README.md", "examples/use.snru", "interop/js/package.json", "saanru.toml", "src/lib.snru", "src/part.snru", "tests/t.snru"]
    names = lambda out: re.findall(r"^ *[\d.]+ \w+  (?!in )(.*)$", out, re.M)
    listing = lambda dir: sorted(str(f.relative_to(dir)) for f in dir.rglob("*") if not f.is_dir())

    before = listing(reg)
    status, out, err = saanru(p, "publish", "--dry-run", **env)
    expect("publish --dry-run", (0, want, ""), (status, names(out), err))
    has("publish --dry-run", f"nothing was written; `saanru publish` would add mine 1.0.0 to {reg}", out)
    has("publish --dry-run, a size", "\n  4 bytes  LICENSE\n".strip("\n").strip(), out)
    expect("publish --dry-run writes nothing", before, listing(reg))
    status, out, err = saanru(p / "src", "publish", **env)
    expect("publish", (0, want, ""), (status, names(out), err))
    has("publish", f"published mine 1.0.0 to {reg}\n", out)
    expect("what was published", want, listing(reg / "mine/1.0.0"))
    for args in (["publish"], ["publish", "--dry-run"]):
        status, _, err = saanru(p, *args, **env)
        expect(f"{args} again", (1, True), (status, "mine 1.0.0 is in" in err and "a published version never changes" in err))
    expect("nothing else in the folder", ["1.0.0"], [f.name for f in (reg / "mine").iterdir()])
    # In a repository git says the same about ignored files.
    git(p, "init", "-q")
    expect("in a repository", want, names(saanru(p, "publish", "--dry-run", "--registry", str(TMP / "reg diamond"))[1]))
    user = project("user", 'mine = "1"', show("mine"))
    expect("install what was published", 0, saanru(user, "install", **env)[0])
    ok("run it", "10005\n", user, "run")

    # What is refused.
    manifest = (p / "saanru.toml").read_text()
    for old, new, message in (
        ('license = "MIT"\n', "", "needs `license`"),
        ('description = "The package mine"\n', 'description = ""\n', "needs `description`"),
        ('name = "mine"', 'name = "Mine"', "`Mine` cannot be the name of a package"),
        ('name = "mine"', 'name = "npm"', "`npm` is a reserved name"),
        ('version = "1.0.0"', 'version = "1.0"', "`1.0` is not a version"),
        ('version = "1.0.0"', 'version = "1.0.0+x"', "build metadata"),
        ('dep = "1"', 'dep = "../../folders/c"', "saanru.toml:8: `dep` is in the folder ../../folders/c, which nobody else has"),
    ):
        write(p / "saanru.toml", manifest.replace(old, new))
        fails(f"publish with {new!r}", message, p, "publish", **env)
    write(p / "saanru.toml", manifest.replace("1.0.0", "1.1.0"))
    lib = (p / "src/lib.snru").read_text()
    write(p / "src/lib.snru", lib + "fn wrong() -> i64 { true }\n")
    fails("publish with an error", ["error[E_TYPE_MISMATCH]", "the package has errors, so it was not published"], p, "publish", **env)
    write(p / "src/lib.snru", "mod generated;\n" + lib)
    fails("publish with an ignored module", "src/generated.snru, which is not part of it", p, "publish", **env)
    write(p / "src/lib.snru", "mod near;\n" + lib)
    write(TMP / "roots/near.snru", "fn x() {}\n")
    fails("publish with a module from elsewhere", "roots/near.snru, which is not part of it", p, "publish", SAANRU_PATH=str(TMP / "roots"), **env)
    write(p / "src/lib.snru", lib)
    fails("publish into nothing", "there is no folder", p, "publish", "--registry", str(TMP / "nowhere"))
    expect("nothing of that was published", ["1.0.0"], [f.name for f in (reg / "mine").iterdir()])

    # A git repository: an empty one, then one with a history and hooks.
    bare = TMP / "bare/registry one.git"
    git(TMP, "init", "-q", "--bare", "-b", "trunk", str(bare))
    at = f"file://{bare}#packages/saanru"
    status, out, err = saanru(p, "publish", "--registry", at)
    expect("publish into an empty repository", (0, ""), (status, err))
    branch = git(bare, "for-each-ref", "--format=%(refname)")
    seed = TMP / "work/seed"
    git(TMP, "clone", "-q", "-b", branch.rsplit("/", 1)[-1], str(bare), str(seed))
    put(seed / "packages/saanru", "dep", "1.0.0")
    put(seed / "packages/saanru", "big", "1.0.0", "fn big() -> i64 { 12345 }\n")
    write(seed / "docs/other.txt", "not for a package\n")
    write(seed / ".gitattributes", "*.snru text eol=crlf ident\n")
    git(seed, "add", "-A")
    git(seed, "commit", "-qm", "Seed")
    git(seed, "push", "-q")
    write(p / "saanru.toml", manifest.replace("1.0.0", "1.2.0"))
    status, out, err = saanru(p, "publish", SAANRU_REGISTRY=at)
    expect("publish into a repository", (0, True, ""), (status, out.endswith(f"published mine 1.2.0 to {at}\n"), err))
    expect("the commit", "Publish mine 1.2.0", git(bare, "log", "-1", "--format=%s", branch))
    tree = git(bare, "ls-tree", "-r", "--name-only", branch).split("\n")
    expect("the files in the commit", [f"packages/saanru/mine/1.2.0/{f}" for f in want], [f for f in tree if "/mine/1.2.0/" in f])
    expect("nothing else changed", True, {"docs/other.txt", ".gitattributes", "packages/saanru/dep/1.0.0/saanru.toml", "packages/saanru/mine/1.1.0/saanru.toml"} <= set(tree))
    fails("publish into it again", "mine 1.2.0 is in", p, "publish", SAANRU_REGISTRY=at)

    # Only the files of the packages that are needed come over.
    shutil.rmtree(ENV["SAANRU_CACHE"])
    relative = project("relative cache", 'mine = "1"', show("mine"), at)
    expect("a cache with a relative name", 0, saanru(relative, "install", SAANRU_CACHE="kept here")[0])
    user = project("git user", "", show("mine"), at)
    ok("install from it", "installed dep 1.0.0\ninstalled mine 1.2.0\n", user, "install", "mine@>=1")
    ok("run it", "10005\n", user, "run")
    cache = next(d for d in Path(ENV["SAANRU_CACHE"], "registry").iterdir() if (d / "HEAD").exists())
    objects = git(cache, "cat-file", "--batch-all-objects", "--batch-check=%(objectname)").split()
    here = lambda path: git(bare, "rev-parse", f"{branch}:{path}") in objects
    # The manifests of all versions decide, of the rest only one version is needed.
    expect("what the cache has", [True, False, False, True],
           [here(f) for f in ("packages/saanru/mine/1.2.0/src/lib.snru", "packages/saanru/big/1.0.0/src/lib.snru", "docs/other.txt", "packages/saanru/mine/1.1.0/saanru.toml")])
    expect("one commit of the history", "1", git(cache, "rev-list", "--all", "--count"))
    ok("search", "big   1.0.0  The package big\ndep   1.0.0  The package dep\nmine  1.2.0  The package mine\n", user, "search")
    ok("search --json", '{"name":"mine","version":"1.2.0","description":"The package mine"}\n', user, "search", "--json", "PACK", "mine")
    ok("search for nothing", f"no package with `zebra` in its name or description in {at}\n", user, "search", "zebra")
    ok("search in the cache", "big  1.0.0  The package big\n", user, "search", "big", "--offline")

    # A repository that takes no push.
    hook = bare / "hooks/pre-receive"
    write(hook, "#!/bin/sh\necho 'only by pull request' >&2\nexit 1\n")
    hook.chmod(0o755)
    head = git(bare, "rev-parse", branch)
    write(p / "saanru.toml", manifest.replace("1.0.0", "1.3.0"))
    status, out, err = saanru(p, "publish", SAANRU_REGISTRY=at)
    expect("a push that is refused", (1, head), (status, git(bare, "rev-parse", branch)))
    has("a push that is refused", "only by pull request", err)
    left = re.search(r"The commit is the branch `(.*)` in (.*)\.\n", err)
    expect("a push that is refused says where the commit is", True, bool(left))
    if left:
        has("the commands", f"git -C '{left[2]}' push ADDRESS-OF-YOUR-COPY publish-mine-1.3.0", err)
        copy = TMP / "bare/copy.git"
        git(TMP, "clone", "-q", "--bare", str(bare), str(copy))
        git(TMP, "-C", left[2], "push", "-q", str(copy), left[1])
        has("the commit that was left", "packages/saanru/mine/1.3.0/src/lib.snru", git(copy, "ls-tree", "-r", "--name-only", left[1]))


def together():
    """Two installs at once, and several that all want the same new repository."""
    reg = TMP / "bare/busy.git"
    git(TMP, "init", "-q", "--bare", "-b", "main", str(reg))
    seed = TMP / "work/busy"
    for name in "abcdef":
        put(seed, name, "1.0.0", deps='z = "1"')
    put(seed, "z", "1.0.0")
    git(seed, "init", "-q", "-b", "main")
    git(seed, "add", "-A")
    git(seed, "commit", "-qm", "all")
    git(seed, "push", "-q", str(reg), "main")
    shutil.rmtree(ENV["SAANRU_CACHE"])
    one = project("together", "", "fn main() {}\n", "../../bare/busy.git")
    others = [project(f"together {i}", 'z = "1"', show("z"), "../../bare/busy.git") for i in range(3)]
    jobs = [(one, ["install", name]) for name in "abcdef"] + [(p, ["install"]) for p in others]
    running = [subprocess.Popen([SAANRU, *args], cwd=p, env=ENV, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, stdin=subprocess.DEVNULL) for p, args in jobs]
    results = [(r.communicate(timeout=900), r.returncode) for r in running]
    expect("all of them worked", [0] * len(jobs), [code for _, code in results])
    noise = [line for (_, err), _ in results for line in err.splitlines() if line != "note: waiting for another `saanru` to finish"]
    expect("and said nothing else", [], noise)
    expect("nobody's package is lost", {n: "1.0.0" for n in "abcdefz"}, locked(one))
    ok("everything is there", "nothing to do, 7 package(s) in use\n", one, "install")
    for p in others:
        ok("each project runs", "10000\n", p, "run")


def without_manifest():
    """A program without a saanru.toml, and `mod std;` in more than one place."""
    dir = TMP / "plain"
    write(dir / "main.snru", "mod std;\nmod a;\nmod b;\nfn main() { let v = a::make(); println(b::count(&v), a::util::two(), b::util::two()); }\n")
    write(dir / "a.snru", "mod std;\nmod util;\nfn make() -> std::vec::Vec<i64> { let mut v = std::vec::empty<i64>(); v.push(util::two()); v }\n")
    write(dir / "b.snru", "mod util;\nmod std;\nuse std::vec::Vec;\nfn count(v: &Vec<i64>) -> i64 { v.len() + util::two() }\n")
    write(dir / "util.snru", "fn two() -> i64 { 2 }\n")
    for args in (["run"], ["run", "--interp"]):
        ok(f"{args} without saanru.toml", "3 2 2\n", TMP, *args, str(dir / "main.snru"))
    fails("install without saanru.toml", "there is no `saanru.toml` in this folder or above it; `saanru new DIR` makes a package", dir, "install")
    expect("remove without a name", (1, "", True), (lambda r: (r[0], r[1], "needs the name of a package" in r[2]))(saanru(dir, "remove")))


def watching():
    """`check --watch` looks again when the packages have come."""
    put(TMP / "reg watch", "seen", "1.0.0")
    p = project("watching", 'seen = "1"', show("seen"), "../../reg watch")
    with open(TMP / "watch.log", "w") as log:
        watch = subprocess.Popen([SAANRU, "check", "--watch", "--max-checks", "2"], cwd=p, env=ENV, stdout=log, stderr=log)
        while "[saanru watch] checked" not in (TMP / "watch.log").read_text() and watch.poll() is None:
            time.sleep(0.01)
        ok("install while somebody watches", "installed seen 1.0.0\n", p, "install")
        try:
            expect("check --watch after it", 0, watch.wait(60))
        except subprocess.TimeoutExpired:
            watch.kill()
            failures.append("check --watch did not notice the install")


def libraries():
    """The C libraries of a package are linked into the program that uses it."""
    reg = TMP / "reg libraries"
    folder = put(reg, "maths", "1.0.0", "extern fn tgamma(x: f64) -> f64;\nfn four() -> f64 { tgamma(5.0) }\n")
    with open(folder / "saanru.toml", "a") as f:
        f.write('\n[link]\nlibs = ["m", "no_such_library"]\n')
    p = project("libraries", 'maths = "1"', "mod maths;\nfn main() { println(maths::four()); }\n", "../../reg libraries")
    expect("install maths", 0, saanru(p, "install")[0])
    status, _, err = saanru(p, "build")
    expect("the library that is not there", (1, True), (status, "no_such_library" in err or "failed with" in err))
    write(p / "src/main.snru", "fn main() { println(1); }\n")
    expect("a package that the program does not load", 0, saanru(p, "build")[0])


def sources():
    """`[link]` of a package: its own C, or on a Mac Objective-C, is compiled into the program that uses it."""
    mac = sys.platform == "darwin"
    dir, reg = TMP / "work/player", TMP / "reg sources"
    reg.mkdir()
    code = "extern fn player_version(text: CStr) -> i32;\nfn version() -> i64 { player_version(cstr_from(\"abc\")) as i64 }\n"
    package(dir, "player", "1.0.0", code, **{
        "interop/player.m": '#import <Foundation/Foundation.h>\n#include "player.h"\nint player_version(const char *s) { return (int)[NSString stringWithUTF8String:s].length + PLAYER; }\n',
        "interop/player.c": '#include <string.h>\n#include "player.h"\nint player_version(const char *s) { return (int)strlen(s) + PLAYER; }\n',
        "interop/include/player.h": "#define PLAYER 100\n", "more/player.h": "#define PLAYER 200\n", "more/x.c": "",
    })
    about = (dir / "saanru.toml").read_text()
    table = """
[link]
flags = ["-Iinterop/include"]
[link.macos]
frameworks = ["Foundation"]
sources = ["interop/player.m"]
[link.linux]
libs = "m"
sources = ["interop/player.c"]
"""
    file = "interop/player.m" if mac else "interop/player.c"

    # What others would not get is refused.
    for what, old, new, parts in (
        ("a source file outside of the package", "interop/player.c", "more/x.c", ["saanru.toml:14: `more/x.c` is not part of the package"]),
        ("a folder outside of the package", "interop/include", "more", ["`more` in the `flags` of `[link]` is not part of the package"]),
        ("a source file that is not there", "interop/player.c", "interop/none.c", ["cannot find `interop/none.c`"]),
    ):
        write(dir / "saanru.toml", about + table.replace(old, new))
        fails(f"publish {what}", parts, dir, "publish", SAANRU_REGISTRY=str(reg))
    write(dir / "saanru.toml", about + table)
    good = (dir / file).read_text()
    write(dir / file, good.replace('"player.h"', '"../more/player.h"'))
    fails("publish a header outside of the package", f"`{file}` includes `more/player.h`, which is not part of the package", dir, "publish", SAANRU_REGISTRY=str(reg))
    write(dir / file, good.replace("return", "retrun"))
    fails("publish a source file with an error", ["the sources of the package have errors", f"{file}:3:"], dir, "publish", SAANRU_REGISTRY=str(reg))
    write(dir / file, good)
    expect("publish player", (0, True), (lambda r: (r[0], "interop/include/player.h" in r[1]))(saanru(dir, "publish", SAANRU_REGISTRY=str(reg))))

    p = project("sources", 'player = "1"', show("player"), "../../reg sources")
    lines = ["installed player 1.0.0", "  gives the C compiler -Iinterop/include", "  compiles interop/player.m, links Foundation on macOS (effect `extern`)",
             "  compiles interop/player.c, links m on Linux (effect `extern`)"]
    ok("install player", "\n".join(lines) + "\n", p, "install")
    ok("install player again", "nothing to do, 1 package(s) in use\n", p, "install")
    ok("run it", "103\n", p, "run")
    ok("run it from another folder", "103\n", TMP, "run", str(p / "src/main.snru"))
    expect("build it", 0, saanru(p, "build", "-o", "app")[0])
    expect("what was built", "103\n", subprocess.run([p / "app"], capture_output=True, text=True).stdout)
    # A package in a folder is compiled where it is, and a change in it counts at once.
    q = project("sources near", 'player = "../../work/player"', show("player"))
    saanru(q, "install")
    ok("a package in a folder", "103\n", q, "run")
    write(dir / "interop/include/player.h", "#define PLAYER 300\n")
    ok("a change in its header", "303\n", q, "run")
    # What it does nobody knows, so whoever limits the effects has to allow it.
    status, out, _ = saanru(p, "audit", "src/main.snru", "--json")
    effects = [json.loads(line) for line in out.splitlines()]
    expect("its effect", (0, True), (status, any(e.get("fn") == "player" and e.get("through") == file and e["file"].endswith("player-1.0.0/saanru.toml") for e in effects)))
    write(p / "saanru.toml", (p / "saanru.toml").read_text() + '[capabilities]\nallow = ["print"]\n')
    write(p / "src/main.snru", "fn main() { println(1); }\n")
    fails("a project that allows printing", "package `player` requires service `extern`", p, "check", "src/main.snru")
    write(p / "saanru.toml", (p / "saanru.toml").read_text().replace('["print"]', '["print", "extern"]'))
    expect("a project that allows both", 0, saanru(p, "check", "src/main.snru")[0])


# ---- packages of npm, PyPI and crates.io ----

LEFT = "exports.version = '%s';\nexports.pad = (text, n) => text.padStart(n);\n"
SAMPLE = "version = '%s'\ndef shout(text): return text.upper() + '!'\n"
MATHS = """pub fn version() -> i64 { %d }
#[cfg(feature = "twice")] pub fn twice(n: i64) -> i64 { n * 2 }
#[cfg(feature = "thrice")] pub fn thrice(n: i64) -> i64 { n * 3 }
#[cfg(feature = "plain")] pub fn plain() -> bool { true }
#[cfg(not(feature = "plain"))] pub fn plain() -> bool { false }
pub struct Adder { n: i64 }
impl Adder { pub fn new(n: i64) -> Adder { Adder { n } } pub fn add(&self, m: i64) -> i64 { self.n + m } }
"""


def tar(top, files):
    """The bytes of a `.tgz`, in which all files are in the folder `top`."""
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w:gz") as t:
        for name, text in files.items():
            info = tarfile.TarInfo(f"{top}/{name}")
            info.size = len(text.encode())
            t.addfile(info, io.BytesIO(text.encode()))
    return out.getvalue()


def npm_registry(packages):
    """A server with {name: {version: files}}, and its address."""
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            path = urllib.parse.unquote(self.path.split("?")[0]).strip("/")
            name, _, file = path.partition("/-/")
            body = None
            if file:
                body = tars.get((name, file.removesuffix(".tgz")))
            elif name in packages:
                versions = {}
                for v in packages[name]:
                    sum = base64.b64encode(hashlib.sha512(tars[name, v]).digest()).decode()
                    versions[v] = {"name": name, "version": v, "dist": {"tarball": f"{url}/{name}/-/{v}.tgz", "integrity": "sha512-" + sum}}
                body = json.dumps({"name": name, "versions": versions, "dist-tags": {"latest": max(versions)}}).encode()
            self.send_response(200 if body else 404)
            self.end_headers()
            self.wfile.write(body or b"{}")

        def log_message(self, *args):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    url = f"http://127.0.0.1:{server.server_port}"
    tars = {(name, v): tar("package", {"package.json": json.dumps({"name": name, "version": v}), **files}) for name, all in packages.items() for v, files in all.items()}
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return url


def wheel(dir, name, version, files, more=""):
    module, info = name.lower(), f"{name}-{version}.dist-info"
    files = {**files, f"{info}/METADATA": f"Metadata-Version: 2.1\nName: {name}\nVersion: {version}\n{more}", f"{info}/WHEEL": "Wheel-Version: 1.0\nGenerator: saanru\nRoot-Is-Purelib: true\nTag: py3-none-any\n"}
    dir.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(dir / f"{name}-{version}-py3-none-any.whl", "w") as z:
        for path, text in files.items():
            z.writestr(path, text)
        z.writestr(f"{info}/RECORD", "".join(f"{p},,\n" for p in [*files, f"{info}/RECORD"]))


def crate(dir, name, version, lib, features, deps=""):
    """A crate in a registry of Cargo that is a folder."""
    lines = "".join(f"{f} = []\n" if not isinstance(features, dict) else f"{f} = {json.dumps(features[f])}\n" for f in features)
    text = f'[package]\nname = "{name}"\nversion = "{version}"\nedition = "2021"\n[features]\n{lines}'
    data = tar(f"{name}-{version}", {"Cargo.toml": text, "src/lib.rs": lib})
    dir.mkdir(parents=True, exist_ok=True)
    (dir / f"{name}-{version}.crate").write_bytes(data)
    index = dir / "index" / name[:2] / name[2:4] / name
    index.parent.mkdir(parents=True, exist_ok=True)
    about = {"name": name, "vers": version, "deps": [], "cksum": hashlib.sha256(data).hexdigest(), "features": features, "yanked": False}
    with open(index, "a") as f:
        f.write(json.dumps(about) + "\n")


def worlds():
    """The three sources, as environment for `saanru`."""
    server = npm_registry({
        "left": {v: {"index.js": LEFT % v} for v in ("1.0.0", "1.2.0", "2.0.0")},
        "@kr/scoped": {"1.0.0": {"index.js": "exports.ten = () => 10;\n"}},
    })
    wheels = TMP / "wheels"
    for v in ("1.0", "1.1", "2.0"):
        wheel(wheels, "Kr_Sample", v, {"kr_sample.py": SAMPLE % v}, "Provides-Extra: more\nRequires-Dist: kr-extra; extra == 'more'\n")
    wheel(wheels, "kr_extra", "1.0", {"kr_extra.py": "def ten(): return 10\n"})
    crates = TMP / "crates"
    for v, n in (("1.0.0", 10000), ("1.1.0", 10100), ("2.0.0", 20000)):
        crate(crates, "kr-maths", v, MATHS % n, {"default": ["plain"], "plain": [], "twice": [], "thrice": []})
    crate(crates, "serde", "1.0.0", "pub fn one() -> i64 { 1 }\n", {"default": [], "derive": [], "rc": []})
    home = TMP / "cargo home"
    write(home / "config.toml", f'[source.crates-io]\nreplace-with = "here"\n[source.here]\nlocal-registry = {json.dumps(str(crates))}\n[net]\ngit-fetch-with-cli = true\n')
    ENV.update(npm_config_registry=server, npm_config_cache=str(TMP / "npm cache"), npm_config_update_notifier="false", npm_config_userconfig=str(TMP / "npmrc"),
               PIP_NO_INDEX="1", PIP_FIND_LINKS=wheels.as_uri(), PIP_CONFIG_FILE=os.devnull, CARGO_HOME=str(home), SAANRU_REGISTRY=str(TMP / "reg needs"))


def needy(name, version, source, deps="", npm=None, pip="", cargo="", **files):
    """A package in the registry that needs packages of others."""
    if npm:
        files["interop/npm/package.json"] = json.dumps({"private": True, "dependencies": npm}, indent=2) + "\n"
    if pip:
        files["interop/python/requirements.txt"] = pip
    if cargo:
        files["interop/rust/Cargo.toml"] = f'[package]\nname = "x"\nversion = "0.1.0"\n\n[lib]\npath = "saanru.rs"\n\n[dependencies]\n{cargo}\n\n[workspace]\n'
    return package(TMP / "reg needs" / name / version, name, version, source, deps, **files)


FOREIGN = ("interop/npm/package.json", "interop/npm/package-lock.json", "interop/python/requirements.txt", "interop/rust/Cargo.toml", "interop/rust/Cargo.lock", "interop/packages.toml")


def listed(p):
    """What a project lists of the three sources."""
    text = lambda file: (p / file).read_text() if (p / file).exists() else ""
    npm = json.loads(text(FOREIGN[0]) or "{}").get("dependencies", {})
    cargo = text(FOREIGN[3]).partition("[dependencies]\n")[2].split("\n\n")[0].splitlines()
    return npm, text(FOREIGN[2]).splitlines(), cargo


def saanru_lines(out):
    """What `saanru` itself printed, without npm and pip."""
    ours = ("installed ", "added ", "updated ", "removed ", "nothing to do", "npm: ", "pypi: ", "rust: ", "restored ")
    return [line for line in out.splitlines() if line.startswith(ours) and not re.match(r"(added|removed|changed) \d+ package", line)]


def does(what, want, cwd, *args, notes=(), **env):
    """Works, and `saanru` prints `want` and the notes."""
    status, out, err = saanru(cwd, *args, **env)
    said = [line[6:] for line in err.splitlines() if line.startswith("note: ")]
    expect(what, (0, want, list(notes)), (status, saanru_lines(out) if status == 0 else out + err, said))


def breaks(what, parts, cwd, *args, **env):
    """Fails, and leaves every file as it was."""
    files = lambda: {str(f.relative_to(cwd)): f.read_bytes() for d in ("interop", ".") for f in (cwd / d).glob("**/*" if d == "interop" else "*")
                     if f.is_file() and not {"node_modules", "target"} & set(f.relative_to(cwd).parts)}
    before = files()
    status, out, err = saanru(cwd, *args, **env)
    expect(what, 1, status)
    for part in parts:
        has(what, part, err)
    expect(what + ": the files are as they were", before, files())


ALL_THREE = """extern rust fn double(n: i64) -> i64 = kr_maths::twice;
fn all(text: str) -> String {
    let left: String = npm::left.pad(text, 5);
    let mut loud: String = python::kr_sample.shout(left);
    let adder = rust::kr_maths::Adder::new(double(20));
    str_push(loud, int_to_str(adder.add(2)));
    loud
}
fn near() -> i64 { python::kr_near_helper.nine() }
fn written() -> i64 { counted("abc") }
extern python fn counted(text: str) -> i64 {
    import kr_near_helper
    return len(text) + kr_near_helper.nine()
}
extern js fn beside() -> i64 { return require('./beside.js').eleven + require('@kr/scoped').ten(); }
"""


def needs():
    """What packages need of npm, PyPI and crates.io comes and goes with them."""
    worlds()
    needy("all", "1.0.0", ALL_THREE, npm={"left": "^1", "@kr/scoped": "*"}, pip="kr-sample[more] >=1, <2  # why\n",
          cargo='kr-maths = { version = "1", features = ["twice"] }', **{"src/kr_near_helper.py": "def nine(): return 9\n", "src/beside.js": "exports.eleven = 11;\n"})
    needy("through", "1.0.0", "mod all;\nfn all(text: str) -> String { all::all(text) }\n", 'all = "1"')
    needy("plain", "1.0.0", "fn one() -> i64 { 1 }\n")
    main = "mod through;\nmod all;\nfn main() { println(through::all(\"ab\")); println(all::near(), all::written(), all::beside()); }\n"

    p = project("needs", "", main)
    does("a package without needs", ["installed plain 1.0.0"], p, "install", "plain")
    expect("it brings no files", False, (p / "interop").exists() or (p / ".saanru/python").exists())
    before = state(p)
    does("a package that needs all three, through another", [
        "installed all 1.0.0", "installed through 1.0.0", "npm: added left@^1 (for all), @kr/scoped@* (for all)", "pypi: added kr-sample[more] >=1, <2 (for all)",
        'rust: added kr-maths = { version = "1", features = ["twice"] } (for all)'], p, "install", "through")
    want = {"@kr/scoped": "^1.0.0", "left": "^1.2.0"}, ["kr-sample[more] >=1, <2"], ['kr-maths = { version = "1", features = ["twice"] }']
    expect("what the project lists", want, listed(p))
    write(p / "saanru.toml", (p / "saanru.toml").read_text().replace("[dependencies]\n", '[dependencies]\nall = "1"\n'))
    does("and by the project itself", ["nothing to do, 3 package(s) in use", *(f"restored {s} packages in {p}" for s in ("npm", "pypi", "rust"))], p, "install")
    expect("run it", (0, "   AB!42\n9 12 21\n", ""), saanru(p, "run"))
    expect("a file of an installed package", 0, saanru(p, "check", str(p / ".saanru/packages/all-1.0.0/src/lib.snru"), "--lib")[0])
    git(p, "init", "-q")
    seen = sorted(line.split()[-1] for line in git(p, "status", "--porcelain", "-uall").splitlines())
    expect("what git does not ignore", [
        "interop/npm/.gitignore", "interop/npm/package-lock.json", "interop/npm/package.json", "interop/packages.toml", "interop/python/requirements.txt",
        "interop/rust/.gitignore", "interop/rust/Cargo.lock", "interop/rust/Cargo.toml", "interop/rust/saanru.rs", "interop/rust/src/lib.rs",
        "packages.lock", "saanru.toml", "src/main.snru"], seen)
    shutil.rmtree(p / ".git")
    saved = [(p / f).read_bytes() for f in FOREIGN]
    for gone in ("interop/npm/node_modules", ".saanru", "interop/rust/target"):
        shutil.rmtree(p / gone)
    note = "packages of npm and PyPI and crates.io were left out, because they need the network; run `saanru install` without `--offline`"
    does("restore offline", ["installed all 1.0.0", "installed plain 1.0.0", "installed through 1.0.0"], p, "install", "--offline", notes=[note])
    does("restore", ["nothing to do, 3 package(s) in use", *(f"restored {s} packages in {p}" for s in ("npm", "pypi", "rust"))], p, "install")
    expect("run it after that", (0, "   AB!42\n9 12 21\n"), saanru(p, "run")[:2])
    expect("restore changes no file", saved, [(p / f).read_bytes() for f in FOREIGN])
    does("remove one that another still needs", ["nothing to do, 3 package(s) in use"], p, "remove", "all")
    does("remove offline", ["removed all 1.0.0", "removed through 1.0.0"], p, "remove", "through", "--offline", notes=[note])
    does("and later", ["nothing to do, 1 package(s) in use", "npm: removed @kr/scoped@^1.0.0, left@^1.2.0", "pypi: removed kr-sample[more] >=1, <2", "rust: removed kr-maths"], p, "install")
    expect("nothing is left of it", ([], False, before), ([str(f) for f in p.glob("interop")], (p / ".saanru/python").exists(), state(p)))

    # The project decides, and what it asked for itself stays.
    needy("one", "1.0.0", "\n", npm={"left": "^1"}, pip="Kr.Sample>=1; python_version >= '3'\n", cargo='kr-maths = { version = "1", features = ["twice"], default-features = false }')
    needy("two", "1.0.0", "\n", npm={"left": "^1.1"}, pip="kr_sample<2\n", cargo='kr-maths = { version = "1.0", features = ["thrice"], default-features = false }')
    needy("three", "1.0.0", "\n", npm={"left": "^2"})
    needy("four", "1.0.0", "\n", pip="kr-sample>=2\n")
    needy("five", "1.0.0", "\n", cargo='kr-maths = "2"')
    q = project("needs of two", "", "extern rust fn plain() -> bool = kr_maths::plain;\nextern rust fn twice(n: i64) -> i64 = kr_maths::twice;\nextern rust fn thrice(n: i64) -> i64 = kr_maths::thrice;\nfn main() { println(plain(), twice(2), thrice(2)); }\n")
    does("one", ["installed one 1.0.0", "npm: added left@^1 (for one)", "pypi: added Kr.Sample>=1; python_version >= '3' (for one)",
                 'rust: added kr-maths = { version = "1", default-features = false, features = ["twice"] } (for one)'], q, "install", "one")
    does("two, with other features and ranges", ["installed two 1.0.0", "npm: added left@^1 ^1.1 (for one, two)", "pypi: added kr_sample<2 (for two)",
         'rust: added kr-maths = { version = "1, 1.0", default-features = false, features = ["thrice", "twice"] } (for one, two)'], q, "install", "two")
    expect("the features of both", (0, "false 4 6\n"), saanru(q, "run")[:2])
    breaks("a range of npm that does not fit", ["npm failed", "`three` asks for left@^2", "`one` asks for left@^1", "nothing was changed"], q, "install", "three")
    breaks("a version of Python that does not fit", ["pip install failed", "`four` asks for kr-sample>=2"], q, "install", "four")
    breaks("a version of Cargo that does not fit", ["failed to select a version", '`five` asks for kr-maths = "2"', "`one` asks for kr-maths"], q, "install", "five")
    does("still the same", ["nothing to do, 2 package(s) in use", *(f"restored {s} packages in {q}" for s in ("npm", "pypi", "rust"))], q, "install")
    does("take one of them", ["removed two 1.0.0", "npm: added left@^1 (for one)", "pypi: removed kr_sample<2", 'rust: added kr-maths = { version = "1", default-features = false, features = ["twice"] } (for one)'], q, "remove", "two")
    expect("what is left", ({"left": "^1.2.0"}, ["Kr.Sample>=1; python_version >= '3'"]), listed(q)[:2])
    for source, spec in (("npm", "left@1.0.0"), ("pypi", "kr-sample==1.0"), ("rust", "kr-maths@2")):
        expect(f"ask for {spec}", 0, saanru(q, "install", source, spec)[0])
    expect("it is no matter of packages any more", False, (q / "interop/packages.toml").exists())
    mine = listed(q)
    notes = [f"`two` asks for {a} and this project has {b}; it gets the one of the project" for a, b in (
        ("left@^1.1", "left@^1.0.0"), ("kr_sample<2", "kr-sample==1.0"),
        ('kr-maths = { version = "1.0", default-features = false, features = ["thrice"] }', 'kr-maths = { version = "2", default-features = false, features = ["twice"] }'))]
    status, out, err = saanru(q, "install", "two")
    expect("a project that lists all of it", (0, ["installed two 1.0.0"], notes), (status, saanru_lines(out), [l[6:] for l in err.splitlines() if "`two`" in l]))
    does("remove both", ["removed one 1.0.0", "removed two 1.0.0"], q, "remove", "one", "two")
    expect("what the project asked for stays", mine, listed(q))

    # The same requirement, once from a package and once by hand.
    q = project("adopted", "", "fn main() {}\n")
    does("from a package", ["installed three 1.0.0", "npm: added left@^2 (for three)"], q, "install", "three")
    expect("and by hand", 0, saanru(q, "install", "npm", "left@^2")[0])
    does("so it stays", ["removed three 1.0.0"], q, "remove", "three")
    expect("it is there", {"left": "^2.0.0"}, listed(q)[0])

    # A crate for some systems alone, and Rust that is written in the package.
    needy("some", "1.0.0", "extern rust fn six() -> i64 { kr_maths::twice(3) }\nfn n() -> i64 { six() }\n", **{
        "interop/rust/Cargo.toml": "[target.'cfg(any(unix, windows))'.dependencies]\nkr-maths = { version = \"1\", features = [\"twice\"] }\n[target.'cfg(target_os = \"none\")'.dependencies]\nkr-maths = \"2\"\n[dev-dependencies]\nkr-tool = \"1\"\n"})
    q = project("targets", "", "mod some;\nfn main() { println(some::n()); }\n")
    does("for some systems", ["installed some 1.0.0", 'rust: added kr-maths = { version = "1", features = ["twice"] } for cfg(any(unix, windows)) (for some), kr-maths = "2" for cfg(target_os = "none") (for some)'], q, "install", "some")
    expect("run it", (0, "6\n", ""), saanru(q, "run"))
    does("and away", ["removed some 1.0.0", "rust: removed kr-maths, kr-maths"], q, "remove", "some")
    expect("no section of it is left", (False, False), ("target." in ((q / FOREIGN[3]).read_text() if (q / FOREIGN[3]).exists() else ""), (q / "interop/packages.toml").exists()))

    # When the last source fails, what the first ones did goes back.
    needy("half", "1.0.0", "\n", npm={"@kr/scoped": "1"}, pip="kr-extra\n", cargo='kr-maths = "9"')
    q = project("half", "", "fn main() {}\n")
    expect("ask for left", 0, saanru(q, "install", "npm", "left")[0])
    breaks("a crate that is not there", ["failed to select a version"], q, "install", "half")
    expect("what is installed", ["left"], sorted(d.name for d in (q / "interop/npm/node_modules").iterdir() if not d.name.startswith(".")))
    expect("no environment is left", False, (q / ".saanru/python").exists() or (q / "interop/python").exists())

    # A newer version needs less, and more.
    needy("moves", "1.0.0", "\n", npm={"left": "^1", "@kr/scoped": "1"})
    q = project("moves", "", "fn main() {}\n")
    does("the old one", ["installed moves 1.0.0", "npm: added left@^1 (for moves), @kr/scoped@1 (for moves)"], q, "install", "moves@>=1")
    needy("moves", "1.1.0", "\n", npm={"left": "^2"}, cargo='kr-maths = "1"')
    does("nothing moves by itself", ["nothing to do, 1 package(s) in use", f"restored npm packages in {q}"], q, "install")
    does("the new one", ["updated moves 1.0.0 to 1.1.0", "npm: added left@^2 (for moves); removed @kr/scoped@^1.0.0", 'rust: added kr-maths = "1" (for moves)'], q, "update")
    expect("what it lists then", ({"left": "^2.0.0"}, [], ['kr-maths = "1"']), listed(q))
    needy("moves", "1.2.0", "\n")
    does("one that needs nothing", ["updated moves 1.1.0 to 1.2.0", "npm: removed left@^2.0.0", "rust: removed kr-maths"], q, "update", "moves")
    expect("nothing is left", False, (q / "interop").exists())

    # From a folder, where paths work, and from git, where they do not.
    near = package(TMP / "folders/uses", "uses", "0.1.0", "extern rust fn crate_own() -> i64 = kr_own::own;\nfn own() -> i64 { let n: i64 = python::len(python::kr_sample.shout(\"\")); n + npm::kr_mine.six() + crate_own() }\n", **{
        "interop/npm/package.json": '{\n  "dependencies": {\n    "kr_mine": "file:../../mine"\n  }\n}\n', "mine/package.json": '{"name": "kr_mine", "version": "1.0.0"}', "mine/index.js": "exports.six = () => 6;\n",
        "interop/python/requirements.txt": "./wheels/Kr_Sample-2.0-py3-none-any.whl\n",
        "interop/rust/Cargo.toml": '[package]\nname = "x"\nversion = "0.1.0"\n[dependencies]\nkr_own = { path = "../../own" }\n', "own/Cargo.toml": '[package]\nname = "kr_own"\nversion = "1.0.0"\n', "own/src/lib.rs": "pub fn own() -> i64 { 5 }\n"})
    (near / "wheels").mkdir()
    shutil.copy(TMP / "wheels/Kr_Sample-2.0-py3-none-any.whl", near / "wheels")
    q = project("from a folder", "", "mod uses;\nfn main() { println(uses::own()); }\n")
    does("install a folder", ["added uses 0.1.0 from ../../folders/uses", "npm: added kr_mine@file:../../../../folders/uses/mine (for uses)",
         "pypi: added ../../folders/uses/wheels/Kr_Sample-2.0-py3-none-any.whl (for uses)", 'rust: added kr_own = { path = "../../../../folders/uses/own" } (for uses)'], q, "install", "../../folders/uses")
    expect("run it", (0, "12\n", ""), saanru(q, "run"))
    does("install it again", ["nothing to do, 1 package(s) in use", *(f"restored {s} packages in {q}" for s in ("npm", "pypi", "rust"))], q, "install")
    bare = TMP / "bare/uses.git"
    git(TMP, "init", "-q", "--bare", "-b", "main", str(bare))
    git(near, "init", "-q", "-b", "main")
    git(near, "add", "-A")
    git(near, "commit", "-qm", "paths")
    git(near, "push", "-q", str(bare), "main")
    q = project("from git", "", "fn main() {}\n")
    breaks("a repository with paths", ["the package `uses` is refused: interop/npm/package.json:3: `kr_mine` comes from ../../mine, which is only on this computer"], q, "install", f"file://{bare}")
    expect("nothing of it is there", False, (q / "interop").exists())
    write(near / "interop/npm/package.json", '{"dependencies": {"left": "^1"}}\n')
    shutil.rmtree(near / "interop/python")
    # A crate from git: an address that others have too, which git finds on this computer.
    git(near / "own", "init", "-q", "-b", "main")
    git(near / "own", "add", "-A")
    git(near / "own", "commit", "-qm", "own")
    write(TMP / "gitconfig", (TMP / "gitconfig").read_text() + f'[url "file://{near}/own"]\n\tinsteadOf = https://saanru.invalid/own\n')
    write(near / "interop/rust/Cargo.toml", '[dependencies.mine]\npackage = "kr_own"\ngit = "https://saanru.invalid/own"\nbranch = "main"\n')
    write(near / "src/lib.snru", "extern rust fn own() -> i64 = mine::own;\n")
    git(near, "add", "src", "interop")
    git(near, "commit", "-qam", "no paths")
    git(near, "push", "-q", str(bare), "main")
    write(q / "src/main.snru", "mod uses;\nfn main() { println(uses::own()); }\n")
    does("a repository without", ["installed uses 0.1.0", "npm: added left@^1 (for uses)", 'rust: added mine = { branch = "main", git = "https://saanru.invalid/own", package = "kr_own" } (for uses)'], q, "install", f"file://{bare}")
    expect("run it with a crate from git", (0, "5\n"), saanru(q, "run")[:2])

    # Without the native tools, and when the last step fails.
    q = project("without tools", "", "fn main() {}\n")
    only_git = TMP / "only git"
    only_git.mkdir()
    (only_git / "git").symlink_to(shutil.which("git"))
    bare_path = {"PATH": str(only_git)}
    for name, tool in (("three", "`npm`"), ("four", "`python3`"), ("five", "`cargo`")):
        breaks(f"without {tool}", [f"error: there is no {tool} on the PATH, and it installs packages of", "install "], q, "install", name, **bare_path)
        expect(f"without {tool} nothing is there", False, (q / "interop").exists())
    does("offline it is not needed", ["installed three 1.0.0"], q, "install", "three", "--offline", notes=["packages of npm were left out, because they need the network; run `saanru install` without `--offline`"], **bare_path)
    does("and comes later", ["nothing to do, 1 package(s) in use", "npm: added left@^2 (for three)"], q, "install")
    shutil.rmtree(q / ".saanru")
    status, out, err = saanru(q, "install", **bare_path)
    expect("restore without npm", (1, "installed three 1.0.0\n", "error: there is no `npm` on the PATH, and it installs packages of npm; install Node.js, which has it\n"), (status, out, err))
    if os.name == "posix" and os.getuid():
        (q / "saanru.toml").rename(q / "manifest")
        (q / "saanru.toml").symlink_to("locked/saanru.toml")
        (q / "locked").mkdir()
        (q / "manifest").rename(q / "locked/saanru.toml")
        (q / "locked").chmod(0o555)
        breaks("a manifest that cannot be written", ["cannot write"], q, "install", "five")
        expect("no crate is left", False, (q / "interop/rust").exists())
        (q / "locked").chmod(0o755)

    # A folder without a saanru.toml, and one with packages of others alone.
    alone = TMP / "no manifest"
    write(alone / "interop/npm/package.json", '{"dependencies": {"left": "1.0.0"}}\n')
    does("without a saanru.toml", [f"restored npm packages in {alone}"], alone, "install")
    expect("it is there", True, (alone / "interop/npm/node_modules/left/index.js").exists())
    write(alone / "saanru.toml", "")
    does("without packages of Saanru", [f"restored npm packages in {alone}"], alone, "install")

    # Flags for one crate.
    q = project("features", "", "fn main() {}\n")
    status, out, _ = saanru(q, "install", "rust", "kr-maths@1", "--features", "twice,thrice", "--no-default-features")
    expect("features", (0, ['kr-maths = { version = "1", default-features = false, features = ["twice", "thrice"] }']), (status, listed(q)[2]))
    status, out, _ = saanru(q, "install", "rust", "serde", "--features", "rc")
    expect("serde", (0, True), (status, "added the feature `derive` of serde, with which structs of Saanru are read and written\n" in out))
    expect("serde in the manifest", 'serde = { version = "1.0.0", features = ["derive", "rc"] }', next(l for l in listed(q)[2] if l.startswith("serde")).replace('"rc", "derive"', '"derive", "rc"'))
    for args in (["npm", "left", "--features", "a"], ["pypi", "x", "--no-default-features"], ["plain", "--features", "a"], ["rust", "--features", "a"]):
        breaks(f"{args}", ["is about one crate of Rust; write `saanru install rust CRATE --"], q, "install", *args)

    publish_needs()


def publish_needs():
    """What `saanru publish` takes along, and what it refuses."""
    q = package(TMP / "work/wraps", "wraps", "1.0.0", "extern rust fn twice(n: i64) -> i64 = kr_maths::twice;\nmod three;\nfn sum(n: i64) -> i64 { rust::kr_maths::Adder::new(n).add(twice(n)) }\n", 'three = "1"')
    for args in (["install"], ["install", "rust", "kr-maths@1", "--features", "twice"], ["install", "pypi", "kr-sample"]):
        expect(f"prepare: {args}", 0, saanru(q, *args)[0])
    write(q / "interop/python/requirements.txt", "--index-url https://h/simple\nkr-sample\n")
    write(q / "interop/rust/src/lib.rs", '#[no_mangle] pub extern "C" fn x() {}\n')
    status, out, err = saanru(q, "publish")
    want = ["interop/npm/package-lock.json", "interop/npm/package.json", "interop/packages.toml", "interop/python/requirements.txt", "interop/rust/Cargo.lock", "interop/rust/Cargo.toml", "interop/rust/saanru.rs", "interop/rust/src/lib.rs"]
    expect("publish", (0, want), (status, re.findall(r"  (interop/\S+)$", out, re.M) if status == 0 else err))
    for part in ("interop/python/requirements.txt:1: `--index-url https://h/simple` stays here", "interop/rust/src/lib.rs has code, which programs that use the package do not get"):
        has("publish says what others do not get", part, err)
    user = project("user of wraps", "", "mod wraps;\nfn main() { println(wraps::sum(3)); }\n")
    does("what needs a package itself is told from what its packages do", ["installed three 1.0.0", "installed wraps 1.0.0", "npm: added left@^2 (for three)", "pypi: added kr-sample (for wraps)",
         'rust: added kr-maths = { version = "1", features = ["twice"] } (for wraps)'], user, "install", "wraps")
    expect("run what was published", (0, "9\n", ""), saanru(user, "run"))
    write(q / "saanru.toml", (q / "saanru.toml").read_text().replace("1.0.0", "1.1.0"))
    for file, text, message in (
        ("interop/npm/package.json", '{\n  "dependencies": {\n    "a": "^1",\n    "b": "file:../../b"\n  }\n}\n', ":4: `b` comes from ../../b, which is only on this computer; publish it to npm or a git repository, then ask for that, as in `saanru install npm b@VERSION`"),
        ("interop/npm/package.json", '{"dependencies": {"b": "/x/b.tgz"}}', ":1: `b` comes from /x/b.tgz"),
        ("interop/python/requirements.txt", "a\n./wheels/b-1-py3-none-any.whl\n", ":2: `b` comes from ./wheels/b-1-py3-none-any.whl"),
        ("interop/python/requirements.txt", "b @ file:///x/b.whl\n", ":1: `b` comes from file:///x/b.whl"),
        ("interop/python/requirements.txt", "\n-r more.txt\n", ":2: `-r more.txt` is not for a package; write the requirements themselves"),
        ("interop/rust/Cargo.toml", '[dependencies]\na = "1"\nb = { path = "../b", version = "1" }\n', ":3: `b` comes from ../b"),
        ("interop/rust/Cargo.toml", '[dependencies.b]\npath = "/x/b"\n', ":1: `b` comes from /x/b"),
    ):
        old = (q / file).read_text()
        write(q / file, text)
        breaks(f"publish with {text!r}", ["error: " + file + message], q, "publish")
        write(q / file, old)


def installed_audio_projects():
    """Build the example graph and discover tests inside an installed audio package."""
    catalog = Path(__file__).resolve().parents[1] / "registry-saanru"
    registry = TMP / "reg audio projects"
    for name, version in (("audio", "0.2.1"), ("dsp", "0.2.0")):
        shutil.copytree(catalog / name / version, registry / name / version, ignore=shutil.ignore_patterns(".saanru"))
    local = {"SAANRU_REGISTRY": str(registry)}
    consumer = project("audio projects", 'audio = "=0.2.1"', "fn main() {}\n")
    expect("install audio", 0, saanru(consumer, "install", **local)[0])
    installed = consumer / ".saanru/packages/audio-0.2.1"
    for name in ("examples", "tests"):
        nested = installed / name
        before = state(nested)
        expect(f"hydrate audio {name}", 0, saanru(nested, "install", **local)[0])
        expect(f"preserve audio {name} manifest and lock", before, state(nested))
    expect("check installed audio example", 0, saanru(installed, "check", "examples/play.snru")[0])
    status, out, _ = saanru(installed, "test", "tests/audio_test.snru", "--list")
    expect("list installed audio tests", 0, status)
    has("list installed audio tests", "test_place_after_a_seek", out)
    ok("preserve hydrated audio on reinstall", "nothing to do, 1 package(s) in use\n", consumer, "install", "--offline", **local)
    for name in ("examples", "tests"):
        expect(f"keep installed DSP for audio {name}", True, (installed / name / ".saanru/packages/dsp-0.2.0/src/lib.snru").exists())


def missing_tools():
    """The programs that the packages of others need and this computer does not have."""
    missing = [t for t in ("npm", "node", "cargo", "rustc", "rustdoc") if not shutil.which(t)]
    if subprocess.run([sys.executable, "-c", "import ensurepip, venv"], capture_output=True).returncode:
        missing.append("venv")
    return missing


def main():
    if not shutil.which("git"):
        sys.exit("registry_test.py needs git")
    write(TMP / "gitconfig", "[user]\n\tname = Tester\n\temail = tester@example.com\n[init]\n\tdefaultBranch = main\n[core]\n\tautocrlf = true\n[uploadpack]\n\tallowFilter = true\n")
    # A package in a repository of its own: a tag, the newest commit and a branch.
    bare, work = TMP / "bare/tagged.git", TMP / "work/tagged"
    git(TMP, "init", "-q", "--bare", "-b", "main", str(bare))
    package(work, "tagged", "1.0.0", "fn version() -> i64 { 10000 }\n", **{"README.md": "x\n", "notes.txt": "not packed\n"})
    git(work, "init", "-q", "-b", "main")
    git(work, "add", "-A")
    git(work, "commit", "-qm", "one")
    git(work, "tag", "-am", "the first", "v1")
    git(work, "checkout", "-q", "-b", "next")
    package(work, "tagged", "1.5.0", "fn version() -> i64 { 10500 }\n")
    git(work, "commit", "-qam", "next")
    git(work, "checkout", "-q", "main")
    package(work, "tagged", "2.0.0", "fn version() -> i64 { 20000 }\n")
    git(work, "commit", "-qam", "two")
    git(work, "push", "-q", "--all", str(bare))
    git(work, "push", "-q", "--tags", str(bare))

    try:
        requirements()
        forms(bare)
        diamond()
        choices()
        restore(bare)
        attacks()
        publishing()
        together()
        without_manifest()
        libraries()
        sources()
        watching()
        installed_audio_projects()
        missing = missing_tools()
        if missing:
            print(f"packages of npm, PyPI and crates.io were not tested: there is no {', '.join(missing)}")
        else:
            needs()
    except (OSError, KeyError, StopIteration) as e:
        # A step before it went wrong, and says more.
        failures.append(f"the test stopped with {e!r}")
    if failures:
        print("FAIL (packages):")
        for f in failures:
            print("  " + f)
        sys.exit(1)
    print(f"packages: {checks} of {checks} checks passed")


try:
    main()
finally:
    shutil.rmtree(TMP, ignore_errors=True)
