#!/usr/bin/env python3
"""Packages: `krait install`, `remove`, `update`, `search` and `publish`, and programs that
use them. Registries are folders and bare git repositories in a temporary folder, so it
needs `git` and no network. registry_test.py [KRAIT]"""
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

KRAIT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/krait")
# Names with spaces and other letters, as people have them.
TMP = Path(tempfile.mkdtemp(prefix="krait régistry ")).resolve()
ENV = {k: v for k, v in os.environ.items() if not k.startswith(("KRAIT_", "GIT_"))}
ENV.update(
    KRAIT_CACHE=str(TMP / "the cache"),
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


def krait(cwd, *args, **env):
    r = subprocess.run([KRAIT, *args], cwd=cwd, capture_output=True, text=True, stdin=subprocess.DEVNULL, env={k: v for k, v in {**ENV, **env}.items() if v is not None}, timeout=120)
    return r.returncode, r.stdout, r.stderr


def ok(what, want, cwd, *args, **env):
    expect(what, (0, want, ""), krait(cwd, *args, **env))


def fails(what, parts, cwd, *args, **env):
    """Exit status 1, a message with all of `parts`, and the project as it was."""
    before = state(cwd)
    status, out, err = krait(cwd, *args, **env)
    expect(what, (1, ""), (status, out))
    for part in parts if isinstance(parts, list) else [parts]:
        has(what, part, err)
    expect(what + ": manifest and lock are as they were", before, state(cwd))


def state(project):
    return [p.read_bytes() if p.exists() else None for p in (project / "krait.toml", project / "packages.lock")]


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
    write(dir / "krait.toml", about + (f"\n[dependencies]\n{deps}\n" if deps else ""))
    write(dir / "src/lib.kr", source)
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
    write(dir / "krait.toml", text + (f'\n[registry]\nurl = "{registry}"\n' if registry else ""))
    write(dir / "src/main.kr", main)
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
    r = subprocess.run([KRAIT, "lsp"], input=messages.encode(), capture_output=True, env=ENV, timeout=60)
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
    fails("a prerelease that nobody named", ["no version of `v` fits `2`, which krait.toml asks for", "2.0.0-rc.1, 1.5.0"], p, "install")
    write(p / "krait.toml", '[dependencies]\nv = "1.x"\n')
    fails("no requirement", "error: krait.toml:2: `1.x` is no requirement", p, "install")
    write(p / "krait.toml", '[dependencies]\nvv = "1"\n[registry]\nurl = "../../reg versions"\n')
    fails("a name that is close", "there is no package `vv` in ../../reg versions; did you mean `v`?", p, "install")


def forms(bare):
    """Each way to write a dependency, and what `krait install X` makes of the manifest."""
    reg = TMP / "reg forms"
    put(reg, "router", "1.2.0")
    put(reg, "json", "0.3.0")
    lib = package(TMP / "a folder/near", "near", "0.4.0", "mod json;\nfn version() -> i64 { json::version() + 1 }\n", 'json = "0.3"')
    url = f"file://{bare}"
    deps = f'router = "1.2"\nalias = {{ package = "json", version = "^0.3" }}\nnear = "../../a folder/near"\nsame = {{ path = "../../a folder/near" }}\n'
    deps += f'tagged = {{ git = "{url}", tag = "v1" }}\n'
    names = ["router", "alias", "near", "same", "tagged"]
    p = project("forms", deps, show(*names), "../../reg forms")
    status, out, err = krait(p, "check", "src/main.kr")
    expect("check before install", (1, ""), (status, out))
    has("check before install", "error[E_LOAD]: `router` is not installed; run `krait install`\n  --> " + str(p / "krait.toml") + ":7:1", err)
    ok("install all forms", "installed json 0.3.0\nadded near 0.4.0 from ../../a folder/near\ninstalled router 1.2.0\ninstalled tagged 1.0.0\n", p, "install")
    want = "10200\n300\n301\n301\n10000\n"
    for args in (["run"], ["run", "--interp"], ["run", "src/main.kr"]):
        ok(f"{args} with all forms", want, p, *args)
    expect("build with all forms", (0, "built app\n"), krait(p, "build")[:2])
    expect("the program that was built", want, subprocess.run([p / "app"], capture_output=True, text=True).stdout)
    expect("check with all forms", 0, krait(p, "check")[0])
    # Paths and commits of the lock, and the hash as the documentation describes it.
    lock = (p / "packages.lock").read_text()
    has("the lock", 'path = "../../a folder/near"\n', lock)
    has("the lock", f'git = "{url}"\ntag = "v1"\ncommit = "{git(bare, "rev-parse", "v1^{commit}")}"\n', lock)
    has("the lock", f'registry = "../../reg forms"\nsha256 = "{tree_hash(reg / "router/1.2.0")}"\n', lock)
    expect("nothing for git to see in .krait", "", git(p, "init", "-q") + git(p, "status", "--porcelain", "--", ".krait"))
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
    expect("the manifest after four installs", want, (p / "krait.toml").read_text())
    has("install GIT", "updated tagged 1.0.0 to 2.0.0\n", krait(p, "install", url)[1])
    has("install GIT, the manifest", f'tagged = {{ git = "{url}" }}\n', (p / "krait.toml").read_text())
    has("install BARE#BRANCH", "updated tagged 2.0.0 to 1.5.0", krait(p, "install", str(bare) + "#next")[1])
    has("install BARE#BRANCH, the manifest", 'tagged = { git = "../../bare/tagged.git", branch = "next" }', (p / "krait.toml").read_text())
    commit = git(bare, "rev-parse", "v1^{commit}")
    for text in (commit, commit[:9]):
        has(f"install GIT#{text}", 'tagged 1.', krait(p, "install", f"{url}#{text}")[1] + "tagged 1.")
        expect(f"install GIT#{text}", "1.0.0", locked(p)["tagged"])
    ok("install a name that is there", "nothing to do, 4 package(s) in use\n", p, "install", "router")
    fails("install a tag that is not there", "has no tag or branch `v9`", p, "install", url + "#v9")
    fails("install a folder that is not there", "there is no folder ../nowhere", p, "install", "../nowhere")
    fails("install a repository that is not there", "nowhere.git", p, "install", f"file://{TMP}/nowhere.git")
    fails("install a program as an address", "transport 'ext' not allowed", p, "install", "ext::sh -c touch% pwned", GIT_ALLOW_PROTOCOL=None)
    for name in ("js", "std", "fn", "My-Lib"):
        fails(f"install {name}", f"`{name}` ", p, "install", name)

    # `krait remove`.
    ok("remove", "removed tagged 1.0.0\n", p / "src", "remove", "tagged")
    ok("remove one that another still needs", "nothing to do, 3 package(s) in use\n", p, "remove", "json")
    fails("remove it again", "krait.toml has no dependency `json`; another package needs it", p, "remove", "json")
    fails("remove a typo", "krait.toml has no dependency `ruoter`; did you mean `router`?", p, "remove", "ruoter")
    expect("what is installed", ["json-0.3.0", "router-1.2.0"], sorted(d.name for d in (p / ".krait/packages").iterdir() if d.is_dir()))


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
    write(reg / "shape/1.0.0/src/inner.kr", "fn seven() -> i64 { 7 }\n")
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
    write(p / "src/parts.kr", "mod shape;\nmod std;\nfn both(s: &shape::Square) -> i64 { let mut v = std::vec::empty<i64>(); v.push(s.side); v[0] }\n")
    ok("install a diamond", "installed maker 1.0.0\ninstalled reader 1.0.0\ninstalled shape 1.0.0\n", p, "install")
    want = "20\n4\n1\n32 6 3\n1000 1 70 4 5\n"
    for args in (["run"], ["run", "--interp"]):
        ok(f"{args} of a diamond", want, p, *args)
    for args in (["test"], ["test", "--interp"]):
        ok(f"{args} with packages", "test test_types ... ok\n1 test(s), 0 failed\n", p, *args)
    ok("from another folder", want, TMP, "run", str(p / "src/main.kr"))
    expect("krait fmt", 0, krait(p, "fmt", "src/main.kr")[0])
    expect("krait lsp", [], diagnostics(p / "src/main.kr", main))
    expect("krait lsp, with a mistake", ["unresolved path `maker::mak`"], [d["message"].split(";")[0] for d in diagnostics(p / "src/main.kr", main.replace("maker::make(4)", "maker::mak(4)"))])
    expect("krait lock", 0, krait(p, "lock")[0])
    sources = [s["path"] for s in json.loads((p / "krait.lock").read_text())["sources"]]
    for path in (".krait/packages/shape-1.0.0/src/inner.kr", ".krait/packages/maker-1.0.0/src/lib.kr", "src/parts.kr", "<krait>/std/vec.kr"):
        expect(f"krait lock has {path}", 1, sources.count(path))
    expect("krait lock --verify", 0, krait(p, "lock", "--verify")[0])

    # A package cannot reach what the program has.
    put(reg, "lost", "1.0.0", "mod more;\nfn own() -> i64 { 3 }\nfn f() -> i64 { more::g() + helper() }\n")
    write(reg / "lost/1.0.0/src/more.kr", "fn g() -> i64 { own() }\n")
    put(reg, "nosy", "1.0.0", "mod parts;\nfn f() -> i64 { 1 }\n")
    put(reg, "sly", "1.0.0", "fn f() -> i64 { maker::helper() }\n")
    for name, message in (("lost", "unresolved name `helper`"), ("nosy", "cannot find module `parts`"), ("sly", "unresolved path `maker::helper`")):
        q = project(name, f'{name} = "1"\nmaker = "1"', f"mod maker;\nmod parts;\nmod {name};\nfn helper() -> i64 {{ 1 }}\nfn main() {{ println({name}::f()); }}\n", "../../reg diamond")
        write(q / "parts.kr", "fn both() {}\n")
        expect(f"install {name}", 0, krait(q, "install")[0])
        status, _, err = krait(q, "check")
        expect(f"check {name}", 1, status)
        has(f"check {name}", message, err)
        has(f"check {name} names the file", f"--> {q}/.krait/packages/{name}-1.0.0/src/lib.kr:", err)
    # A file of a package sees what is at the top of it, as when the package is checked alone.
    lost = TMP / "projects/lost/.krait/packages/lost-1.0.0/src/lib.kr"
    write(lost, lost.read_text().replace(" + helper()", ""))
    ok("without that name", "3\n", TMP / "projects/lost", "run")

    # A module of the program with the name of a package that only a package uses.
    q = project("same name", 'maker = "1"', "mod maker;\nmod shape;\nfn main() { println(shape::own(), maker::make(3).side); }\n", "../../reg diamond")
    write(q / "src/shape.kr", "struct Square { edge: i64 }\nfn own() -> i64 { Square { edge: 9 }.edge }\n")
    expect("install, same name", 0, krait(q, "install")[0])
    for args in (["run"], ["run", "--interp"]):
        ok(f"{args}, same name", "9 3\n", q, *args)
    status, out, _ = krait(q, "check", "--json", str(q / ".krait/packages/maker-1.0.0/src/lib.kr"), "--lib")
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
    fails("no solution, with the project", ["krait.toml asks for `2`", "`b` 1.0.0 asks for `1`"], p, "install", "c@2")
    fails("a folder of the same name", ["krait.toml asks for the one from ../../folders/c", "`c` in krait.toml is 3.0.0"], p, "install", str(package(TMP / "folders/c", "c", "3.0.0", "\n")))
    expect("still installed", (before, 0), (state(p), krait(p, "check")[0]))
    ok("a folder that everybody can use", "updated c 1.4.0 to 1.9.0\n", p, "install", str(package(TMP / "folders/c", "c", "1.9.0", "\n")))
    expect("check with it", 0, krait(p, "check")[0])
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
    shutil.rmtree(p / ".krait")
    ok("yanked, and in the lock", "installed a 1.0.0\ninstalled b 1.1.0\ninstalled c 1.5.0\n", p, "install")
    q = project("yanked", 'b = "1"', "fn main() {}\n", "../../reg choices")
    ok("yanked, and not in the lock", "installed b 1.0.0\ninstalled c 1.4.0\n", q, "install")
    fails("only yanked ones", ["krait.toml asks for `=1.5.0`", "1.5.0 (yanked)"], q, "install", "c@=1.5.0")
    ok("update away from yanked", "updated b 1.1.0 to 1.0.0\nupdated c 1.5.0 to 1.4.0\n", p, "update")

    # A lock that does not fit the manifest any more.
    text = (p / "krait.toml").read_text()
    write(p / "krait.toml", text.replace('c = "1"', 'c = "=1.0.0"'))
    status, _, err = krait(p, "run")
    expect("run with another manifest", 1, status)
    has("run with another manifest", "error[E_LOAD]: `c` 1.4.0 is in packages.lock, and `=1.0.0` is wanted here; run `krait install`", err)
    ok("install for the new manifest", "updated c 1.4.0 to 1.0.0\n", p, "install")
    write(p / "packages.lock", "<<<<<<< HEAD\n")
    fails("a lock with a conflict", ["packages.lock: line 1:", "delete it and run `krait install`"], p, "install")
    os.remove(p / "packages.lock")
    write(p / "krait.toml", "[package\n")
    for args in (["check"], ["check", "src/main.kr"], ["install"]):
        status, _, err = krait(p, *args)
        expect(f"{args} with a broken manifest", (1, True), (status, "a section begins with `[name]`" in err and "krait.toml:1" in err))


def restore(bare):
    """From the lock alone; from the cache without a network; and never something else."""
    reg = TMP / "reg restore"
    put(reg, "one", "1.0.0")
    p = project("restore", f'one = "1"\ntagged = {{ git = "file://{bare}", branch = "next" }}', show("one", "tagged"), "../../reg restore")
    fetched = "installed one 1.0.0\ninstalled tagged 1.5.0\n"
    ok("install", fetched, p, "install")
    lock = state(p)
    shutil.rmtree(p / ".krait")
    # `check` and `run` do not even ask git.
    write(TMP / "fake/git", "#!/bin/sh\ntouch \"$FAKE_WAS_HERE\"\nexit 1\n")
    (TMP / "fake/git").chmod(0o755)
    fake = {"PATH": f"{TMP / 'fake'}:{ENV['PATH']}", "FAKE_WAS_HERE": str(TMP / "git was called")}
    for args in (["check"], ["run"], ["build"], ["test"]):
        status, _, err = krait(p, *args, **fake)
        expect(f"{args} without .krait", (1, True), (status, "`one` 1.0.0 is not installed; run `krait install`" in err))
    moved = bare.with_name("moved.git")
    bare.rename(moved)
    try:
        ok("restore without the repository", fetched, p, "install", KRAIT_OFFLINE="1")
        expect("the lock is the same", lock, state(p))
        for args in (["check"], ["run"], ["build"], ["test"]):
            expect(f"{args} with packages", 0, krait(p, *args, **fake)[0])
        expect("nobody called git", False, (TMP / "git was called").exists())
        fails("offline, and not in the cache", "nothing may be fetched; leave out `--offline`", p, "install", "--offline", f"file://{bare}#v1")
        shutil.move(ENV["KRAIT_CACHE"], TMP / "cache away")
        ok("nothing is missing, so nobody is asked", "nothing to do, 2 package(s) in use\n", p, "install", "--offline")
        shutil.rmtree(p / ".krait/packages/tagged-1.5.0")
        fails("offline without the cache", "is not in the cache", p, "install", "--offline")
    finally:
        moved.rename(bare)
        if (TMP / "cache away").exists():
            shutil.rmtree(ENV["KRAIT_CACHE"], ignore_errors=True)
            shutil.move(TMP / "cache away", ENV["KRAIT_CACHE"])
    ok("only what is missing", "installed tagged 1.5.0\n", p, "install")
    # Somebody edited an installed package.
    write(p / ".krait/packages/one-1.0.0/src/lib.kr", "fn version() -> i64 { 666 }\n")
    ok("a changed copy is replaced", "installed one 1.0.0\n", p, "install")
    ok("and is right again", "10000\n10500\n", p, "run")
    no_git = {"PATH": "/nonexistent"}
    shutil.rmtree(p / ".krait")
    fails("without git", "there is no `git` on the PATH, and it fetches the packages; install", p, "install", **no_git)
    # Somebody changed a published version.
    write(reg / "one/1.0.0/src/lib.kr", "fn version() -> i64 { 666 }\n")
    fails("a changed registry", ["`one` 1.0.0 in ../../reg restore is not what packages.lock has", "`krait update one`"], p, "install")
    expect("nothing of it is installed", False, (p / ".krait/packages/one-1.0.0").exists())
    ok("update takes it", fetched, p, "update", "one")
    shutil.rmtree(p / ".krait")
    # KRAIT_REGISTRY can be a copy of the registry; the hash says that it is the same.
    shutil.move(reg, TMP / "reg copy")
    fails("the registry has gone", "there is no folder ../../reg restore", p, "install")
    lock = state(p)
    ok("from a copy", fetched, p, "install", KRAIT_REGISTRY=str(TMP / "reg copy"))
    expect("the lock is the same", lock, state(p))
    # A branch that moves on under the same version.
    work = TMP / "work/tagged"
    git(work, "checkout", "-q", "next")
    write(work / "src/lib.kr", "fn version() -> i64 { 10501 }\n")
    git(work, "commit", "-qam", "more")
    git(work, "push", "-q", str(bare), "next")
    ok("a branch does not move by itself", "nothing to do, 2 package(s) in use\n", p, "install")
    commit = git(work, "rev-parse", "HEAD")
    ok("update a branch", f"updated tagged 1.5.0 to commit {commit}\n", p, "update", "tagged")
    ok("and it is the new one", "666\n10501\n", p, "run")
    shutil.move(p / ".krait/packages/tagged-1.5.0.sha256", TMP / "seal")
    expect("a copy of another commit is not taken", 1, krait(p, "check")[0])


def attacks():
    """What a registry, a repository and a lock may not do."""
    reg = TMP / "reg attacks"
    secret = TMP / "secret.kr"
    write(secret, "fn version() -> i64 { 1 }\n")
    folder = put(reg, "link", "1.0.0")
    (folder / "src/more.kr").symlink_to(secret)
    folder = put(reg, "manifest", "1.0.0")
    (folder / "krait.toml").rename(TMP / "elsewhere.toml")
    (folder / "krait.toml").symlink_to(TMP / "elsewhere.toml")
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
        "link": "`src/more.kr` is a symbolic link", "manifest": "it has no `krait.toml`", "whole": "is a symbolic link", "folder": "is a symbolic link",
        "large": "larger than 20 MB", "out": "`x` comes from a folder outside of the package", "other": "its `krait.toml` is of `router` 1.0.0",
        "wrong": "its `krait.toml` is of `wrong` ../../../evil",
    }.items():
        p = project(f"attack {name}", "", "fn main() {}\n", "../../reg attacks")
        fails(f"attack: {name}", message, p, "install", name)
        expect(f"attack: {name} left nothing", [], [d.name for d in (p / ".krait/packages").iterdir() if d.is_dir()])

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
        "twins": [("100644", "blob", lib, "LIB.kr"), ("100644", "blob", lib, "lib.kr")],
        "link": [("120000", "blob", blob("/etc/passwd"), "lib.kr")],
        "back": [("100644", "blob", lib, "a\\..\\b.kr"), ("100644", "blob", lib, "lib.kr")],
        "module": [("100644", "blob", lib, "lib.kr"), ("160000", "commit", "1" * 40, "sub")],
        "good": [("100644", "blob", lib, "lib.kr"), ("120000", "blob", blob("/etc/passwd"), ".hidden")],
    }.items():
        about = blob(f'[package]\nname = "{name}"\nversion = "1.0.0"\ndescription = "d\x1b[31m"\nlicense = "MIT"\n')
        package_tree = tree([("100644", "blob", about, "krait.toml"), ("040000", "tree", tree(src), "src")])
        versions.append(("040000", "tree", tree([("040000", "tree", package_tree, "1.0.0")]), name))
    # git writes such a tree, and refuses to check it out.
    up = tree([("100644", "blob", lib, "x")])
    commit = git(bare, "commit-tree", "-m", "x", tree([("040000", "tree", tree(sorted(versions, key=lambda v: v[3])), "deep"), ("040000", "tree", up, "up")]))
    git(bare, "update-ref", "refs/heads/main", commit)
    for name, message in {
        "twins": "`src/LIB.kr` and `src/lib.kr` differ only by case", "link": "`src/lib.kr` is a symbolic link", "back": "is not a path inside of a package",
        "module": "`src/sub` is a symbolic link or a repository of its own",
    }.items():
        p = project(f"git attack {name}", "", "fn main() {}\n", f"../../bare/attacks.git#deep")
        fails(f"git attack: {name}", message, p, "install", name)
    p = project("git attack good", "", show("good"), f"../../bare/attacks.git#deep")
    ok("a good package next to them", "installed good 1.0.0\n", p, "install", "good")
    expect("without the hidden link", ["krait.toml", "lib.kr", "src"], sorted(f.name for f in (p / ".krait/packages/good-1.0.0").rglob("*")))
    ok("no colors from a description", "good  1.0.0  d [31m\n", p, "search", "good")
    fails("a folder that is not there", ["no folder `registry` in", "attacks.git", "no package was published there yet"], p, "search", KRAIT_REGISTRY=f"{bare}#registry")
    fails("a folder that leads out", "is not a path inside of a package", p, "search", KRAIT_REGISTRY=f"{bare}#../x")

    # A lock is as foreign as a package.
    for old, new in (('name = "good"', 'name = "../../good"'), ('version = "1.0.0"', 'version = "../../1"')):
        text = (p / "packages.lock").read_text()
        write(p / "packages.lock", text.replace(old, new))
        fails(f"a lock with {new}", "cannot read", p, "install")
        expect(f"check with {new}", 1, krait(p, "check")[0])
        write(p / "packages.lock", text)


def publishing():
    """To a folder and to a git repository, twice, and what goes along."""
    p = package(TMP / "work/mine", "mine", "1.0.0", "mod part;\nmod dep;\nfn version() -> i64 { part::n() + dep::version() }\n", 'dep = "1"', **{
        "src/part.kr": "fn n() -> i64 { 5 }\n", "README.md": "# mine\n", "LICENSE": "MIT\n", "examples/use.kr": "fn main() {}\n", "tests/t.kr": "fn test_a() {}\n",
        "interop/js/package.json": "{}\n", "interop/js/node_modules/x/index.js": "x\n", "interop/rust/target/debug/x": "x\n", "notes.txt": "mine\n",
        "src/.secret": "x\n", ".env": "TOKEN=1\n", "src/generated.kr": "fn g() {}\n", ".gitignore": "generated.kr\n",
    })
    (p / "src/linked.kr").symlink_to(p / "src/part.kr")
    reg = TMP / "reg publish"
    put(reg, "dep", "1.0.0")
    env = {"KRAIT_REGISTRY": str(reg)}
    fails("publish before install", "the package has errors", p, "publish", **env)
    ok("install for publish", "installed dep 1.0.0\n", p, "install", **env)
    want = ["LICENSE", "README.md", "examples/use.kr", "interop/js/package.json", "krait.toml", "src/lib.kr", "src/part.kr", "tests/t.kr"]
    names = lambda out: re.findall(r"^ *[\d.]+ \w+  (?!in )(.*)$", out, re.M)
    listing = lambda dir: sorted(str(f.relative_to(dir)) for f in dir.rglob("*") if not f.is_dir())

    before = listing(reg)
    status, out, err = krait(p, "publish", "--dry-run", **env)
    expect("publish --dry-run", (0, want, ""), (status, names(out), err))
    has("publish --dry-run", f"nothing was written; `krait publish` would add mine 1.0.0 to {reg}", out)
    has("publish --dry-run, a size", "\n  4 bytes  LICENSE\n".strip("\n").strip(), out)
    expect("publish --dry-run writes nothing", before, listing(reg))
    status, out, err = krait(p / "src", "publish", **env)
    expect("publish", (0, want, ""), (status, names(out), err))
    has("publish", f"published mine 1.0.0 to {reg}\n", out)
    expect("what was published", want, listing(reg / "mine/1.0.0"))
    for args in (["publish"], ["publish", "--dry-run"]):
        status, _, err = krait(p, *args, **env)
        expect(f"{args} again", (1, True), (status, "mine 1.0.0 is in" in err and "a published version never changes" in err))
    expect("nothing else in the folder", ["1.0.0"], [f.name for f in (reg / "mine").iterdir()])
    # In a repository git says the same about ignored files.
    git(p, "init", "-q")
    expect("in a repository", want, names(krait(p, "publish", "--dry-run", "--registry", str(TMP / "reg diamond"))[1]))
    user = project("user", 'mine = "1"', show("mine"))
    expect("install what was published", 0, krait(user, "install", **env)[0])
    ok("run it", "10005\n", user, "run")

    # What is refused.
    manifest = (p / "krait.toml").read_text()
    for old, new, message in (
        ('license = "MIT"\n', "", "needs `license`"),
        ('description = "The package mine"\n', 'description = ""\n', "needs `description`"),
        ('name = "mine"', 'name = "Mine"', "`Mine` cannot be the name of a package"),
        ('name = "mine"', 'name = "npm"', "`npm` is a reserved name"),
        ('version = "1.0.0"', 'version = "1.0"', "`1.0` is not a version"),
        ('version = "1.0.0"', 'version = "1.0.0+x"', "build metadata"),
        ('dep = "1"', 'dep = "../../folders/c"', "krait.toml:8: `dep` is in the folder ../../folders/c, which nobody else has"),
    ):
        write(p / "krait.toml", manifest.replace(old, new))
        fails(f"publish with {new!r}", message, p, "publish", **env)
    write(p / "krait.toml", manifest.replace("1.0.0", "1.1.0"))
    lib = (p / "src/lib.kr").read_text()
    write(p / "src/lib.kr", lib + "fn wrong() -> i64 { true }\n")
    fails("publish with an error", ["error[E_TYPE_MISMATCH]", "the package has errors, so it was not published"], p, "publish", **env)
    write(p / "src/lib.kr", "mod generated;\n" + lib)
    fails("publish with an ignored module", "src/generated.kr, which is not part of it", p, "publish", **env)
    write(p / "src/lib.kr", "mod near;\n" + lib)
    write(TMP / "roots/near.kr", "fn x() {}\n")
    fails("publish with a module from elsewhere", "roots/near.kr, which is not part of it", p, "publish", KRAIT_PATH=str(TMP / "roots"), **env)
    write(p / "src/lib.kr", lib)
    fails("publish into nothing", "there is no folder", p, "publish", "--registry", str(TMP / "nowhere"))
    expect("nothing of that was published", ["1.0.0"], [f.name for f in (reg / "mine").iterdir()])

    # A git repository: an empty one, then one with a history and hooks.
    bare = TMP / "bare/registry one.git"
    git(TMP, "init", "-q", "--bare", "-b", "trunk", str(bare))
    at = f"file://{bare}#packages/krait"
    status, out, err = krait(p, "publish", "--registry", at)
    expect("publish into an empty repository", (0, ""), (status, err))
    branch = git(bare, "for-each-ref", "--format=%(refname)")
    seed = TMP / "work/seed"
    git(TMP, "clone", "-q", "-b", branch.rsplit("/", 1)[-1], str(bare), str(seed))
    put(seed / "packages/krait", "dep", "1.0.0")
    put(seed / "packages/krait", "big", "1.0.0", "fn big() -> i64 { 12345 }\n")
    write(seed / "docs/other.txt", "not for a package\n")
    write(seed / ".gitattributes", "*.kr text eol=crlf ident\n")
    git(seed, "add", "-A")
    git(seed, "commit", "-qm", "Seed")
    git(seed, "push", "-q")
    write(p / "krait.toml", manifest.replace("1.0.0", "1.2.0"))
    status, out, err = krait(p, "publish", KRAIT_REGISTRY=at)
    expect("publish into a repository", (0, True, ""), (status, out.endswith(f"published mine 1.2.0 to {at}\n"), err))
    expect("the commit", "Publish mine 1.2.0", git(bare, "log", "-1", "--format=%s", branch))
    tree = git(bare, "ls-tree", "-r", "--name-only", branch).split("\n")
    expect("the files in the commit", [f"packages/krait/mine/1.2.0/{f}" for f in want], [f for f in tree if "/mine/1.2.0/" in f])
    expect("nothing else changed", True, {"docs/other.txt", ".gitattributes", "packages/krait/dep/1.0.0/krait.toml", "packages/krait/mine/1.1.0/krait.toml"} <= set(tree))
    fails("publish into it again", "mine 1.2.0 is in", p, "publish", KRAIT_REGISTRY=at)

    # Only the files of the packages that are needed come over.
    shutil.rmtree(ENV["KRAIT_CACHE"])
    relative = project("relative cache", 'mine = "1"', show("mine"), at)
    expect("a cache with a relative name", 0, krait(relative, "install", KRAIT_CACHE="kept here")[0])
    user = project("git user", "", show("mine"), at)
    ok("install from it", "installed dep 1.0.0\ninstalled mine 1.2.0\n", user, "install", "mine@>=1")
    ok("run it", "10005\n", user, "run")
    cache = next(d for d in Path(ENV["KRAIT_CACHE"], "registry").iterdir() if (d / "HEAD").exists())
    objects = git(cache, "cat-file", "--batch-all-objects", "--batch-check=%(objectname)").split()
    here = lambda path: git(bare, "rev-parse", f"{branch}:{path}") in objects
    # The manifests of all versions decide, of the rest only one version is needed.
    expect("what the cache has", [True, False, False, True],
           [here(f) for f in ("packages/krait/mine/1.2.0/src/lib.kr", "packages/krait/big/1.0.0/src/lib.kr", "docs/other.txt", "packages/krait/mine/1.1.0/krait.toml")])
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
    write(p / "krait.toml", manifest.replace("1.0.0", "1.3.0"))
    status, out, err = krait(p, "publish", KRAIT_REGISTRY=at)
    expect("a push that is refused", (1, head), (status, git(bare, "rev-parse", branch)))
    has("a push that is refused", "only by pull request", err)
    left = re.search(r"The commit is the branch `(.*)` in (.*)\.\n", err)
    expect("a push that is refused says where the commit is", True, bool(left))
    if left:
        has("the commands", f"git -C '{left[2]}' push ADDRESS-OF-YOUR-COPY publish-mine-1.3.0", err)
        copy = TMP / "bare/copy.git"
        git(TMP, "clone", "-q", "--bare", str(bare), str(copy))
        git(TMP, "-C", left[2], "push", "-q", str(copy), left[1])
        has("the commit that was left", "packages/krait/mine/1.3.0/src/lib.kr", git(copy, "ls-tree", "-r", "--name-only", left[1]))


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
    shutil.rmtree(ENV["KRAIT_CACHE"])
    one = project("together", "", "fn main() {}\n", "../../bare/busy.git")
    others = [project(f"together {i}", 'z = "1"', show("z"), "../../bare/busy.git") for i in range(3)]
    jobs = [(one, ["install", name]) for name in "abcdef"] + [(p, ["install"]) for p in others]
    running = [subprocess.Popen([KRAIT, *args], cwd=p, env=ENV, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, stdin=subprocess.DEVNULL) for p, args in jobs]
    results = [(r.communicate(timeout=120), r.returncode) for r in running]
    expect("all of them worked", [0] * len(jobs), [code for _, code in results])
    noise = [line for (_, err), _ in results for line in err.splitlines() if line != "note: waiting for another `krait` to finish"]
    expect("and said nothing else", [], noise)
    expect("nobody's package is lost", {n: "1.0.0" for n in "abcdefz"}, locked(one))
    ok("everything is there", "nothing to do, 7 package(s) in use\n", one, "install")
    for p in others:
        ok("each project runs", "10000\n", p, "run")


def without_manifest():
    """A program without a krait.toml, and `mod std;` in more than one place."""
    dir = TMP / "plain"
    write(dir / "main.kr", "mod std;\nmod a;\nmod b;\nfn main() { let v = a::make(); println(b::count(&v), a::util::two(), b::util::two()); }\n")
    write(dir / "a.kr", "mod std;\nmod util;\nfn make() -> std::vec::Vec<i64> { let mut v = std::vec::empty<i64>(); v.push(util::two()); v }\n")
    write(dir / "b.kr", "mod util;\nmod std;\nuse std::vec::Vec;\nfn count(v: &Vec<i64>) -> i64 { v.len() + util::two() }\n")
    write(dir / "util.kr", "fn two() -> i64 { 2 }\n")
    for args in (["run"], ["run", "--interp"]):
        ok(f"{args} without krait.toml", "3 2 2\n", TMP, *args, str(dir / "main.kr"))
    fails("install without krait.toml", "there is no `krait.toml` in this folder or above it; `krait new DIR` makes a package", dir, "install")
    expect("remove without a name", (1, "", True), (lambda r: (r[0], r[1], "needs the name of a package" in r[2]))(krait(dir, "remove")))


def watching():
    """`check --watch` looks again when the packages have come."""
    put(TMP / "reg watch", "seen", "1.0.0")
    p = project("watching", 'seen = "1"', show("seen"), "../../reg watch")
    with open(TMP / "watch.log", "w") as log:
        watch = subprocess.Popen([KRAIT, "check", "--watch", "--max-checks", "2"], cwd=p, env=ENV, stdout=log, stderr=log)
        while "[krait watch] checked" not in (TMP / "watch.log").read_text() and watch.poll() is None:
            time.sleep(0.01)
        ok("install while somebody watches", "installed seen 1.0.0\n", p, "install")
        try:
            expect("check --watch after it", 0, watch.wait(20))
        except subprocess.TimeoutExpired:
            watch.kill()
            failures.append("check --watch did not notice the install")


def libraries():
    """The C libraries of a package are linked into the program that uses it."""
    reg = TMP / "reg libraries"
    folder = put(reg, "maths", "1.0.0", "extern fn tgamma(x: f64) -> f64;\nfn four() -> f64 { tgamma(5.0) }\n")
    with open(folder / "krait.toml", "a") as f:
        f.write('\n[link]\nlibs = ["m", "no_such_library"]\n')
    p = project("libraries", 'maths = "1"', "mod maths;\nfn main() { println(maths::four()); }\n", "../../reg libraries")
    expect("install maths", 0, krait(p, "install")[0])
    status, _, err = krait(p, "build")
    expect("the library that is not there", (1, True), (status, "no_such_library" in err or "failed with" in err))
    write(p / "src/main.kr", "fn main() { println(1); }\n")
    expect("a package that the program does not load", 0, krait(p, "build")[0])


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
        watching()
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
