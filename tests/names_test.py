#!/usr/bin/env python3
"""What the compiler says instead of what was written: a wrong name gets the closest
ones with their signatures, a name from another language what to write here, and a
collection whose uses disagree both places. The signatures of the builtins and every
piece of advice are compiled as well. names_test.py [SAANRU]"""
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

SAANRU = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/saanru")
SRC = Path(__file__).resolve().parent.parent / "src"
failures = []
checks = 0


def expect(what, want, got):
    global checks
    checks += 1
    if want != got:
        failures.append(f"{what}\n    want {want!r}\n    got  {got!r}")


def errors(text, what="message"):
    """The messages or hints of a program, by line."""
    with open("case.snru", "w") as f:
        f.write(text)
    out = subprocess.run([SAANRU, "check", "--json", "case.snru"], capture_output=True, text=True, timeout=600).stdout
    found = {}
    for line in out.splitlines():
        e = json.loads(line)
        if what in e:
            found.setdefault(e["line"], []).append(e[what])
    return found


def program(*bodies, items=""):
    """One function for each body, on a line of its own from line 4 on."""
    lines = ["mod std;", items.replace("\n", " "), ""]
    lines += [f"fn f{i}() {{ {b} }}" for i, b in enumerate(bodies)]
    return "\n".join([*lines, "fn main() { " + " ".join(f"f{i}();" for i in range(len(bodies))) + " }", ""])


def together(what, bodies, wanted, items=""):
    """Every body has just the error that is wanted, given as a test of its message."""
    found = errors(program(*bodies, items=items))
    for i, (body, want) in enumerate(zip(bodies, wanted)):
        expect(f"{what}: {body}", [want], found.pop(4 + i, []))
    expect(f"{what}: other errors", {}, found)


# A value for each type in the signatures of the builtins.
VALUES = {
    "number": "2", "i64": "1", "f64": "1.5", "bool": "true", "str": '"text"', "String": 'str_from("text")',
    "Ptr": "null_ptr()", "Buffer<T>": "b", "T": "7", "[String; N]": '[str_from("a")]', "fn()": "|| { }",
    "Buffer<u8>": 'str_bytes("a")', "Thread": "spawn(|| { })", "Vec, array or text": "[1, 2]", "values, ...": "1", "K": '"key"',
    "Maybe<T>": "std::result::Maybe::No<i64>()", "&PortEnd": "&p.end",
}


def signatures():
    """The builtins take and give what their signatures say."""
    table = re.search(r"pub const BUILTINS: .*?\n\];", (SRC / "check.rs").read_text(), re.S).group()
    rows = re.findall(r'\("(\w+)", "\((.*?)\)(?: -> (.*?))?"\),', table)
    expect("rows of BUILTINS", table.count("\n    ("), len(rows))
    right, wrong = [], []
    for name, params, ret in rows:
        takes = [p.split(": ")[-1] for p in re.split(r", (?=\w+: )", params)] if params else []
        # `decimals: i64 = 6` can be left out.
        optional = sum(" = " in t for t in takes)
        args = [VALUES[t.split(" = ")[0]] for t in takes]
        if name == "format":
            args[0] = '"{}"'
        result = {"number": "i64", "T": "i64", "V": "i64", "Buffer<T>": "Buffer<i64>", "Maybe<T>": "std::result::Maybe<i64>"}.get(ret, ret)
        start = "let mut b: Buffer<i64> = buffer_filled(2, 0); " if "b" in args else ""
        start += "let p: std::task::Port<i64> = std::task::Port::new(1); " if "&p.end" in args else ""
        call = f"{name}({', '.join(args)})"
        if result == "Thread":
            call = f"let t: Thread = {call}; join(t)"
        elif result:
            call = f"let r: {result} = {call}"
        right.append(f"{start}{call};")
        if optional:
            right.append(f"{start}{name}({', '.join(args[:-optional])});")
        if "values" not in params:
            wrong.append(f"{start}{name}({', '.join(args[1 + optional:] if args else ['1'])});")
    expect("calls of the builtins", {}, errors(program(*right)))
    found = errors(program(*wrong))
    expect("calls with another number of arguments", [], [w for i, w in enumerate(wrong) if 4 + i not in found])


# What each `on` of the table ELSEWHERE is used on.
ON = {
    "fn": ("", ""),
    "String": ('let mut s = str_from("ab"); ', "s."),
    "Vec": ("let mut v = std::vec::new(1, 0); v.push(1); ", "v."),
    "array": ("let mut a = [1, 2]; ", "a."),
    "Map": ("let mut m = std::map::new(); ", "m."),
    "Set": ("let mut s = std::set::new(); ", "s."),
    "Maybe": ("let m = std::result::Maybe::Yes(1); ", "m."),
    "Result": ('let r: std::result::Result<i64, str> = std::result::Result::Ok(1); ', "r."),
    "Channel": ("let c: std::task::Channel<i64> = std::task::Channel::new(1); ", "c."),
    "Task": ("let t = async { 1 }; ", "t."),
    "Reader": ("let input = std::io::Reader::stdin(); ", "input."),
    "number": ("let n = 3; ", "n."),
}
# A `main` that reads as the advice says.
READS = """use std::result::Maybe; fn main() -> std::result::Result<(), String> {{ let input = {};
while let Maybe::Yes(line) = input.line()? {{ println(line); }} std::result::Result::Ok(()) }}"""
# The advice for the first name of each row of ELSEWHERE, followed.
FOLLOWED = {
    "fn Some": "let x = std::result::Maybe::Yes(1);",
    "fn None": "let x: std::result::Maybe<i64> = std::result::Maybe::No;",
    "fn Ok": "let x: std::result::Result<i64, str> = std::result::Result::Ok(1);",
    "fn Err": 'let x: std::result::Result<i64, str> = std::result::Result::Err("e");',
    "fn String::new": "println(str_new());",
    "fn String::from": 'println(str_from("text"));',
    "fn Vec::with_capacity": "let mut v = std::vec::empty(); v.push(1);",
    "fn HashMap::new": "let m = std::map::new(); println(m.len());",
    "fn HashSet::new": "let s = std::set::new(); println(s.len());",
    "fn Box::new": "let t = Tree::Node(Tree::Leaf(1), Tree::Leaf(2));",
    "fn env::args": "for i in 1..arg_count() { println(arg(i)); }",
    "fn env::var": 'println(env("HOME"));',
    "fn process::exit": "fn main() -> i64 { return 3; }",
    "fn fs::read_to_string": 'println(file_read("x"));',
    "fn fs::write": 'file_write("x", "text");',
    "fn File::create": 'file_write("x", "text"); file_append("x", "more");',
    "fn io::stdout": 'print("text");',
    "fn fs::read_dir": 'for name in std::fs::read_dir(".").unwrap() { println(name); }',
    "fn fs::create_dir_all": 'println(std::fs::create_dirs("a/b").is_ok());',
    "fn io::stdin": READS.format("std::io::Reader::stdin()"),
    "fn File::open": READS.format('std::io::Reader::open("x")?'),
    "fn input": "println(read_line()); let input = std::io::Reader::stdin();",
    "fn io::read_to_string": "println(stdin_read_all());",
    "fn thread::spawn": 'let t = spawn(|| { println("a"); }); join(t);',
    "fn thread::sleep": "sleep_ms(1);",
    "fn Instant::now": "println(monotonic_ms());",
    "fn cmp::max": "println(max(1, 2));",
    "fn cmp::min": "println(min(1, 2));",
    "fn panic": 'assert(false, "message");',
    "fn catch_unwind": "println(std::task::attempt(|| { println(1); }).is_err());",
    "fn defer": "std::task::finally(|| { println(1); }, || { println(2); });",
    "fn assert_eq": 'assert(1 == 1, "message");',
    "fn eprintln": 'println("a");',
    "fn to_string": "println(int_to_str(1), float_to_str(1.5));",
    "fn int": 'println(str_parse_int("1"), 1.5 as i64);',
    "fn float": 'println(str_parse_float("1.5"), 1 as f64);',
    "fn import": "use python::math as m; fn main() { println(m.pi); }",
    "fn require": 'use node::fs; use npm::lodash; fn main() { println(fs.existsSync("x"), lodash.camelCase("a b")); }',
    "fn py::embed_start": "use python::math; extern python fn two() -> i64 { return 2 } fn main() { println(math.pi, two()); }",
    "fn node::embed_start": 'use npm::lodash; extern js fn two() -> i64 { return 2 } fn main() { println(lodash.camelCase("a b"), two()); }',
    "fn console": 'println(js::JSON.parse("1"), js::Date.new(0)); js::console.log("a");',
    "fn asyncio": "use python::asyncio; fn main() { asyncio.sleep(1).await; }",
    "fn async": "let t = async { 1 }; let f = || -> i64 { sleep_ms(1); 1 }; println(t.await, f());",
    "fn await": "let t = async { 1 }; println(t.await);",
    "fn tokio::spawn": "let t = async { 1 }; println(t.await);",
    "fn asyncio::gather": "let a = async { 1 }; let b = async { 2 }; println(a.await, b.await);",
    "fn asyncio::wait_for": "let t = async { 1 }; println(std::result::is_yes(&t.await_for(5)));",
    "fn mpsc::channel": "let c = std::task::Channel::new(8); c.send(1);",
    "fn Mutex::new": "let s = std::task::Shared::new(1); let same = s.clone(); same.set(2); println(s.get());",
    "fn round": "println(float_to_str(2.345, 2), floor(2.5 + 0.5));",
    "fn hashlib::sha256": 'println(std::hash::sha256("a"), std::hash::sha256_bytes(&"a".bytes()));',
    "fn length": "println(len([1]));",
    "fn substr": 'println(str_slice("abc", 0, 1));',
    "fn range": "for i in 0..3 { println(i); }",
    "String to_uppercase": "println(s.upper());",
    "String to_lowercase": "println(s.lower());",
    "String as_bytes": "let v = s.bytes(); println(v.len(), v[0]);",
    "String chars": "for i in 0..s.len() { println(s.byte(i)); }",
    "String split_whitespace": 'for p in s.split(" ") { if p.len() > 0 { println(p); } }',
    "String parse": "println(s.to_int(), s.to_float(), s.try_to_int(), s.try_to_float());",
    "String is_empty": "println(s.len() == 0);",
    "String substring": "println(s.slice(0, 1));",
    "String length": "println(s.len());",
    "String to_owned": "println(s.clone());",
    "String push": 'str_push(s, "text");',
    "String as_str": "println(str_len(s));",
    "Vec iter": "for x in &v { println(x); } for i in 0..len(v) { println(v[i]); }",
    "array iter": "for x in &a { println(x); } for i in 0..len(a) { println(a[i]); }",
    "array join": 'let mut v: std::vec::Vec<String> = std::vec::empty(); v.push(str_from("a")); println(v.join(" "), format("{} {}", [str_from("a"), str_from("b")]));',
    "array push": "let mut v = std::vec::empty(); v.push(1);",
    "Vec append": "v.push(2); let w = std::vec::new(1, 0); v.extend(&w);",
    "Vec length": "println(v.len());",
    "Vec includes": "println(v.contains(1));",
    "Vec findIndex": "println(v.position(|x: &i64| -> bool { x > 1 }).is_no());",
    "Vec sorted": "v.sort(); v.sort_by_key(|x: &i64| -> i64 { 0 - x });",
    "Vec forEach": "for x in &v { println(x); }",
    "Vec reduce": "let mut w = std::vec::new(1, 0.5); println(w.fold(0.0, |sum: f64, x: &f64| -> f64 { sum + x }));",
    "Vec delete": "v.remove(0);",
    "Vec with_capacity": "let mut w = std::vec::empty(); w.push(1);",
    "Map contains_key": 'println(m.contains("k"));',
    "Map get_or_default": 'println(m.get_or("k", 1));',
    "Map entry": 'let key = "k"; m.insert(key, m.get_or(key, 0) + 1);',
    "Map put": 'm.insert("k", 1);',
    "Map iter": "for i in 0..m.len() { println(m.key_at(i), m.value_at(i)); }",
    "Map delete": 'm.remove("k");',
    "Map length": "println(m.len());",
    "Set add": 's.insert("k");',
    "Set has": 'println(s.contains("k"));',
    "Set iter": "for i in 0..s.len() { println(s.key_at(i)); }",
    "Set delete": 's.remove("k");',
    "Set length": "println(s.len());",
    "Maybe is_some": "println(m.is_yes());",
    "Maybe is_none": "println(m.is_no());",
    "Maybe expect": "println(m.unwrap());",
    "Maybe unwrap_or_default": "println(m.unwrap_or(3));",
    "Maybe and_then": "match m { std::result::Maybe::Yes(x) => println(x), std::result::Maybe::No => println(0) }",
    "Result expect": "println(r.unwrap());",
    "Result unwrap_or_default": "println(r.unwrap_or(3));",
    "Result and_then": "match r { std::result::Result::Ok(x) => println(x), std::result::Result::Err(e) => println(e) }",
    "Channel recv": "match c.receive() { std::result::Maybe::Yes(x) => println(x), std::result::Maybe::No => println(0) }",
    "Channel put": "c.send(1);",
    "Reader lines": "while let std::result::Maybe::Yes(line) = input.line().unwrap() { println(line); }",
    "Reader read": "println(input.chunk(65536).unwrap() == std::result::Maybe::No);",
    "Reader read_to_string": 'println(file_read("x"), stdin_read_all());',
    "Reader close": "println(input.line().is_ok());",
    "Task join": "println(t.await);",
    "Task done": "println(t.is_done());",
    "number to_string": "println(int_to_str(n), float_to_str(1.5));",
    "number round": "println(float_to_str(2.345, 2), floor(2.5 + 0.5));",
    "number powi": "println(pow(2.0, 3.0));",
    "number wrapping_mul": "let h = 5; println((h * 31) & 0xFFFFFFFF);",
    "use collections::HashMap": "use std::map::Map; fn main() { let m = Map::new(); println(m.len()); }",
    "use collections::HashSet": "use std::set::Set; fn main() { let s = Set::new(); println(s.len()); }",
    "use fs::File": "use std::io::Reader; fn main() { println(Reader::stdin().line().is_ok()); }",
    "use io::Write": 'fn main() { print("text"); file_append("x", "text"); }',
    "use sync::mpsc": "use std::task::Channel; fn main() { let c = Channel::new(1); c.send(1); }",
    "use sync::Mutex": "use std::task::Shared; fn main() { println(Shared::new(1).get()); }",
    "macro println": 'println(1, 2); let (a, b) = (1, 2); println(f"{a} is {b}");',
    "macro format": 'let (a, b) = (1, "b"); println(f"{a} is {b}");',
    "macro vec": "let mut v = std::vec::empty(); v.push(1); let a = [1, 2, 3];",
    "macro assert": 'assert(true, "message");',
    "macro assert_eq": 'assert(1 == 1, "message");',
    "macro panic": 'assert(false, "message");',
}


def other_languages():
    """A name from elsewhere gets its advice, and what the advice says compiles."""
    text = (SRC / "suggest.rs").read_text()
    unquote = lambda s: json.loads(s)
    shared = {n: unquote(v) for n, v in re.findall(r'^const ([A-Z_]+): &str = (".*");$', text, re.M)}
    table = re.search(r"const ELSEWHERE: .*?\n\];", text, re.S).group()
    rows = re.findall(r'^    \("(\w+)", &\[(.*?)\], (.*)\),$', table, re.M)
    expect("rows of ELSEWHERE", table.count("\n    ("), len(rows))
    paths, inside, plain, followed, whole = [], [], [], [], []
    for on, names, hint in rows:
        names = re.findall(r'"(.*?)"', names)
        hint = shared[hint] if hint in shared else unquote(hint)
        row = f"{on} {names[0]}"
        right = FOLLOWED.get(row)
        if right is None:
            failures.append(f"no example in FOLLOWED for the advice on {row}: {hint}")
            continue
        if "fn main" in right:
            whole.append((row, right))
        else:
            followed.append(ON.get(on, ("", ""))[0] + right)
        for name in names:
            if on == "macro":
                got = errors(program(f"{name}!(1);")).get(4)
                expect(f"{name}!", [f"`{name}!` is a macro, and there are none; {hint}"], got)
            elif on == "use":
                got = errors(f"mod std;\nuse std::{name};\nfn main() {{ }}\n").get(2)
                expect(f"use std::{name}", [f"unresolved import `std::{name}`; {hint}"], got)
            elif "::" in name:
                # Without `std` this is a module of Node.js, which only a run looks for.
                if not name.startswith("node::"):
                    paths.append((f"let x = {name}(1);", f"unresolved path `{name}`; {hint}"))
                if name == "fs::read_dir":
                    continue  # std::fs::read_dir exists; its supported call is checked below.
                inside.append((f"let x = std::{name}(1);", f"unresolved path `std::{name}`; {hint}"))
            else:
                start, of = ON[on]
                kinds = {"String": "String", "Vec": "std::vec::Vec<i64>", "array": "[i64; 2]", "Map": "std::map::Map<String, i64>", "Set": "std::set::Set<String>", "Reader": "std::io::Reader",
                         "Channel": "std::task::Channel<i64>", "Task": "std::task::Task<i64>", "Maybe": "std::result::Maybe<i64>", "Result": "std::result::Result<i64, str>", "number": "i64"}
                message = f"unknown function `{name}`" if on == "fn" else None
                plain.append((f"{start}let x = {of}{name}(1);", message, name, kinds.get(on), hint))
    for bodies in (paths, inside):
        together("path", [b for b, _ in bodies], [m for _, m in bodies])
    found = errors(program(*[p[0] for p in plain]))
    for i, (body, message, name, kind, hint) in enumerate(plain):
        wants = [message] if message else [f"type `{kind}` has no method `{name}`", f"type `{kind}` has no methods"]
        expect(body, [True], [any(m == f"{w}; {hint}" for w in wants) for m in found.get(4 + i, [])])
    expect("the advice", {}, errors(program(*followed, items="enum Tree { Leaf(i64), Node(Tree, Tree) }")))
    for row, text in whole:
        expect(f"the advice on {row}", {}, errors("mod std;\n" + text))
    expect("examples without a row", [], sorted(set(FOLLOWED) - {f"{on} {re.findall(chr(34) + '(.*?)' + chr(34), ns)[0]}" for on, ns, _ in rows}))


ITEMS = """
struct Point { x: i64 } impl Point { fn norm(&self) -> i64 { return self.x; } fn moved(&self, by: i64) -> Point { return Point { x: self.x + by }; } }
trait Shape { fn area(&self) -> i64; } impl Shape for Point { fn area(&self) -> i64 { return 0; } }
fn compute_total(n: i64, scale: f64) -> i64 { return n; } fn largest<T>(v: &std::vec::Vec<T>, or: T) -> T { return or; }
fn point() -> Point { return Point { x: 1 }; } fn fill(v: &mut std::vec::Vec<i64>) { v.push(1); }
"""
VEC = "let mut v = std::vec::new(1, 0); "


def closest():
    """The closest names, and nothing when none is close."""
    cases = [
        ("compute_totl(1, 2.0);", "unknown function `compute_totl`; did you mean `compute_total(n: i64, scale: f64) -> i64`?"),
        ("largets(1);", "unknown function `largets`; did you mean `largest<T>(v: &std::vec::Vec<T>, or: T) -> T`?"),
        ('str_lenght("a");', "unknown function `str_lenght`; did you mean `str_len(s: str) -> i64`?"),
        ('prntln("a");', "unknown function `prntln`; did you mean `println(values, ...)`?"),
        ("let twice = |x: i64| -> i64 { return 2 * x; }; twize(1);", "unknown function `twize`; did you mean `twice(i64) -> i64`?"),
        ("qqq(1);", "unknown function `qqq`"),
        (VEC + "v.psuh(1);", "type `std::vec::Vec<i64>` has no method `psuh`; did you mean `push(x: i64)`?"),
        (VEC + "v.qqq();", "type `std::vec::Vec<i64>` has no method `qqq`"),
        (VEC + "push(v, 1);", "unknown function `push`; it is a method: `v.push(x: i64)`"),
        ('str_from("a").trimm();', "type `String` has no method `trimm`; did you mean `trim() -> String`?"),
        ('str_from("a").start_with("a");', "type `String` has no method `start_with`; did you mean `starts_with(prefix: str) -> bool`?"),
        ("point().nrom();", "type `Point` has no method `nrom`; did you mean `norm() -> i64`?"),
        ("point().qqq();", "type `Point` has no method `qqq`; it has `area() -> i64`, `moved(by: i64) -> Point`, `norm() -> i64`"),
        ("let n = 0 - 5; n.abs();", "type `i64` has no methods; write `abs(n)`"),
        (VEC + 'v.join(",");', "type `std::vec::Vec<i64>` has no method `join`; only `std::vec::Vec<String>` has it"),
        (VEC + "v.mpa(|x: i64| -> i64 { x });", "type `std::vec::Vec<i64>` has no method `mpa`; did you mean `map<U>(f: fn(i64) -> U) -> std::vec::Vec<U>`?"),
        ('let n = str_from("5").to_int().unwrap();', "type `i64` has no methods; leave out the `unwrap`: the value is `i64` already"),
    ]
    together("closest", *zip(*cases), items=ITEMS)
    cases = [
        ("std::vec::emty();", "unresolved path `std::vec::emty`; did you mean `std::vec::empty<T>() -> Vec<T>`?"),
        ('std::path::basenam("a");', "unresolved path `std::path::basenam`; did you mean `std::path::basename(p: str) -> String`?"),
        ("let v = Vec::new();", "unresolved path `Vec::new`; add `use std::vec::Vec;`"),
        ("println(i64::MAX);", "unresolved path `i64::MAX`; write `9223372036854775807`"),
        ("println(u8::MIN);", "unresolved path `u8::MIN`; write `0`"),
    ]
    together("path", *zip(*cases))
    expect("without std", ["unresolved path `Vec::new`; add `use std::vec::Vec;`, and `mod std;` to the file with `main`"],
           errors("fn main() {\n let v = Vec::new();\n}\n").get(2))
    expect("all names", ["a path ends in one name; write `use std::result::{A, B};`"],
           errors("mod std;\nuse std::result::*;\nfn main() { }\n").get(2))


def counts():
    """A call with too few or too many arguments is answered with the signature."""
    cases = [
        ('println(str_from("abc").slice(1));', "`slice` expects 2 argument(s), found 1; it is `slice(start: i64, end: i64) -> String`"),
        ('println("abc".slice(1).trim());', "`slice` expects 2 argument(s), found 1; it is `slice(start: i64, end: i64) -> String`"),
        ('println(str_slice("abc", 1));', "`str_slice` expects 3 argument(s), found 2; it is `str_slice(s: str, start: i64, end: i64) -> String`"),
        ('println("a,b".split().len());', "`String::split` expects 1 argument(s), found 0; it is `split(sep: str) -> std::vec::Vec<String>`"),
        (VEC + "println(v.slice(1).len());", "`std::vec::Vec<i64>::slice` expects 2 argument(s), found 1; it is `slice(start: i64, end: i64) -> std::vec::Vec<i64>`"),
        ("point().moved();", "`Point::moved` expects 1 argument(s), found 0; it is `moved(by: i64) -> Point`"),
        ("compute_total(1);", "`compute_total` expects 2 argument(s), found 1; it is `compute_total(n: i64, scale: f64) -> i64`"),
        ('std::path::join("a");', "`std::path::join` expects 2 argument(s), found 1; it is `join(a: str, b: str) -> String`"),
        ("std::io::Reader::stdin().chunk();",
         "`std::io::Reader::chunk` expects 1 argument(s), found 0; it is `chunk(most: i64) -> std::result::Result<std::result::Maybe<String>, String>`"),
    ]
    together("counts", *zip(*cases), items=ITEMS)


def inside():
    """What is wanted is in a `Maybe` or a `Result`, or comes one after the other."""
    m = 'let m = std::result::Maybe::Yes(str_from("a")); '
    taken = "write `if let std::result::Maybe::Yes(x) = m { ... }`"
    cases = [
        ("let input = std::io::Reader::stdin(); while let std::result::Maybe::Yes(line) = input.line() { println(line); }",
         "pattern for enum `std::result::Maybe` used on a value of `std::result::Result<std::result::Maybe<String>, String>`; write `input.line()?`, or `input.line().unwrap()`, for the one in it"),
        ("match std::result::Maybe::Yes(1) { std::result::Result::Ok(x) => println(x), _ => println(0) }",
         "pattern for enum `std::result::Result` used on a value of `std::result::Maybe<i64>`"),
        (m + "println(m.len());", "type `std::result::Maybe<String>` has no method `len`; the `String` in it has: " + taken + ", or `unwrap()`, to take it out"),
        ('std::io::Reader::open("x").line();',
         'type `std::result::Result<std::io::Reader, String>` has no method `line`; the `std::io::Reader` in it has: write `if let std::result::Result::Ok(x) = std::io::Reader::open("x") { ... }`, or `unwrap()`, to take it out'),
        (m + 'println(m == "a");', "cannot compare `std::result::Maybe<String>` with `str`; " + taken + ", and compare `x`, the `String` in it"),
        (m + "let n = 1; println(n != m);", "cannot compare `i64` with `std::result::Maybe<String>`"),
        ("for line in std::io::Reader::stdin() { println(line); }",
         "len expects an array, Vec or str, found `std::io::Reader`; write `while let std::result::Maybe::Yes(line) = input.line()? { ... }`"),
        ("let mut m = std::map::new(); m.insert(1, 1); for x in m { println(x); }",
         "len expects an array, Vec or str, found `std::map::Map<i64, i64>`; write `for i in 0..m.len() { ... m.key_at(i) ... m.value_at(i) ... }`"),
    ]
    together("inside", *zip(*cases))
    expect("`?` in `main`", ["`?` on a `Result` leaves the function with it: expected a function that returns a `Result`, found `()`; write `fn main() -> std::result::Result<(), String>`, and `std::result::Result::Ok(())` at its end"],
           errors("mod std;\nfn main() {\nstd::io::Reader::stdin().line()?; }\n").get(3))
    expect("`Reader` without its name", ["unresolved path `Reader::stdin`; add `use std::io::Reader;`, and `mod std;` to the file with `main`"],
           errors("fn main() {\nlet input = Reader::stdin(); }\n").get(2))


def places():
    """Uses of one collection that disagree: the message has both places."""
    v = "let mut v = std::vec::empty();"
    def became(name, kind, line, col):
        return f"; `{name}` became a `{kind}` at line {line}, column {col}"
    cases = [
        (v + "\nv.push(1);\nv.push(\"a\");", 3,
         "argument 1 of `std::vec::Vec<i64>::push`: expected `i64`, found `str`; use `str_parse_int(...)`" + became("v", "std::vec::Vec<i64>", 4, 8)),
        (v + "\nv.push(true);\nfill(&mut v);", 3,
         "argument 1 of `fill`: expected `std::vec::Vec<i64>`, found `std::vec::Vec<bool>`" + became("v", "std::vec::Vec<bool>", 4, 8)),
        (v + "\nfill(&mut v);\nlet s: String = v[0];", 3,
         "`let s`: expected `String`, found `i64`; use `int_to_str(...)`" + became("v", "std::vec::Vec<i64>", 4, 11)),
        (v + "\nv.push(1);\nif v[0] == \"a\" { }", 3,
         "cannot compare `i64` with `str`" + became("v", "std::vec::Vec<i64>", 4, 8)),
        ("let mut m = std::result::Maybe::No;\nm = std::result::Maybe::Yes(1);\nm = std::result::Maybe::Yes(\"a\");", 3,
         "payload 1 of `std::result::Maybe<i64>::Yes`: expected `i64`, found `str`; use `str_parse_int(...)`" + became("m", "std::result::Maybe<i64>", 4, 29)),
    ]
    for text, line, want in cases:
        got = errors("mod std; fn fill(v: &mut std::vec::Vec<i64>) { }\nfn main() {\n" + text + "\n}\n")
        expect(text, {line + 2: [want]}, got)


def templates():
    """`println("{} is {}", 1, 2)` shows the `format` it stands for, which compiles."""
    start = 'let n: u8 = 5; let s = str_from("s"); let t: f32 = 1.5; '
    cases = [
        ('println("{} is {}", 1, "x")', 'println(f"1 is x")'),
        ('print("{}\\n", s)', 'print(f"{s}\\n")'),
        ('println("{} {}", n, t)', 'println(f"{n} {t}")'),
        ('println("{}", 2.5, 3)', 'println(f"{2.5}", 3)'),
        ('println("{}", 1 < 2)', 'println(f"{1 < 2}")'),
    ]
    say = "`{}` prints this as it is, with the `{{}}`, and the values after it; write `{}`"
    together("template", [start + a + ";" for a, _ in cases], [say.format(a.split("(")[0], b) for a, b in cases])
    fine = ['println("{}")', 'println("{{}}", 1)', 'println("{", 1, "}")', 'println(1, "{}", 2)', 'println("{ }", 1)']
    expect("not a template", {}, errors(program(*[start + b + ";" for _, b in cases], *[a + ";" for a in fine])))


# Rust that there is none of: a program with it on its third line, what is said there
# after the first `; `, and the program that follows the advice.
SYNTAX = [
    ("fn main() { }\npub fn f() { }", "leave out `pub`: other files can use everything", "fn main() { }\nfn f() { }"),
    ("struct P {\npub x: i64 }\nfn main() { }", "leave out `pub`: other files can use everything", "struct P { x: i64 } fn main() { }"),
    ("fn main() { println(N); }\nstatic N: i64 = 5;", "write `const`", "const N: i64 = 5; fn main() { println(N); }"),
    ("fn main() { }\ntype Id = i64;", "there are no type aliases: write the type itself", "fn main() { let id: i64 = 1; }"),
    ("fn main() {\nlet x: usize = 1; }", "use `i64`", "fn main() { let x: i64 = 1; }"),
    ("fn main() {\nprintln(1 as usize); }", "use `i64`", "fn main() { println(1 as i64); }"),
    ("fn main() { }\nconst N: usize = 5;", "use `i64`", "const N: i64 = 5; fn main() { }"),
    ("struct P { x: i64 } fn main() { }\nimpl P { fn new() -> Self { return P { x: 1 }; } }", "write the name of the type",
     "struct P { x: i64 } impl P { fn new() -> P { return P { x: 1 }; } } fn main() { println(P::new().x); }"),
    ("fn main() { }\n#[derive(Clone)]\nstruct P { x: i64 }", "leave out attributes such as `#[derive(Clone)]`",
     "struct P { x: i64 } fn main() { let p = P { x: 1 }; println(p.clone().x, p == p); }"),
    ("fn main() {\nlet a = 'a'; }", 'write `"a"` for a text, or `b\'a\'` for a byte', 'fn main() { println(str_byte("a", 0) == b\'a\', "a"); }'),
    ("fn main() {\nlet a = '\\n'; }", 'write `"\\n"` for a text, or `b\'\\n\'` for a byte', 'fn main() { println("\\n" == "a", str_byte("\\n", 0) == b\'\\n\'); }'),
    ("fn main() {\nlet a = 'é'; }", 'write `"é"`', None),
    ("fn main() {\nlet a = b'é'; }", 'write `"é"` for a text', None),
    ("fn main() { }\nfn f<'a>(s: str) { }", "leave out lifetimes", None),
    ("fn main() { let s = str_from(\"a\"); let v = [s];\nprintln(s); }", "it was given away at line 2, column 45: lend it there with `&s`, or give away `s.clone()`",
     "fn main() { let s = str_from(\"a\"); let v = [s.clone()]; println(s, v[0]); }"),
    ("fn f(v: std::vec::Vec<i64>) { } fn main() { let v = std::vec::new(1, 0); f(v);\nprintln(v.len()); }", "it was given away at line 2, column 76: lend it there with `&v`",
     "fn f(v: &std::vec::Vec<i64>) { } fn main() { let v = std::vec::new(1, 0); f(&v); println(v.len()); }"),
    ("fn main() { let v = std::vec::new(1, 0); for x in v { }\nprintln(v.len()); }", "it was given away at line 2, column 51: lend it there with `&v`",
     "fn main() { let v = std::vec::new(1, 0); for x in &v { } println(v.len()); }"),
    # A closure moves what it uses, and copies numbers.
    ("fn main() { let s = str_from(\"a\"); let f = || { println(s); };\nf(); println(s); }", "the closure at line 2, column 44 took it: lend it in a block around the closure, `{ let r = &s; ... }`, and use `r` in it",
     "fn main() { let s = str_from(\"a\"); { let r = &s; let f = || { println(r); }; f(); } println(s); }"),
    ("fn main() { let mut v = std::vec::empty(); let f = |x: i64| { v.push(x); };\nf(1); println(v.len()); }",
     "the closure at line 2, column 52 took it: lend it in a block around the closure, `{ let r = &mut v; ... }`, and use `r` in it",
     "fn main() { let mut v = std::vec::empty(); { let r = &mut v; let f = |x: i64| { r.push(x); }; f(1); } println(v.len()); }"),
    ("fn main() { let mut n = 0; let f = |x: i64| {\nn += x; }; f(1); println(n); }", "lend `n` in a block around the closure, `{ let r = &mut n; ... }`, and change `r` in it",
     "fn main() { let mut n = 0; { let r = &mut n; let f = |x: i64| { r += x; }; f(1); } println(n); }"),
    ("fn main() { let mut n = 0; let r = &mut n; let f = |x: i64| { r += x; }; f(1);\nprintln(n); }",
     "a closure or a struct has the borrow until their block ends, so put `{ }` around them and the borrow", None),
    ("fn main() { let mut n = 0; let r = &mut n; let a = spawn(|| { r = 1; });\nlet b = spawn(|| { r = 2; }); join(a); join(b); }",
     None, "fn main() { let mut n = 0; let mut m = 0; { let r = &mut n; let q = &mut m; let a = spawn(|| { r = 1; }); let b = spawn(|| { q = 2; }); join(a); join(b); } println(n + m); }"),
    ("fn main() { let s = str_from(\"a\");\nlet (a, b) = (&s, 1); }", "write `let r = &s;`, and use `r`", "fn main() { let s = str_from(\"a\"); let r = &s; println(r); }"),
    ("fn f(\nmut n: i64) -> i64 { n += 1; return n; } fn main() { }", "a parameter or a name in a pattern cannot be `mut`: write `let mut m = n;` in the body",
     "fn f(n: i64) -> i64 { let mut m = n; m += 1; return m; } fn main() { println(f(1)); }"),
    ("fn main() {\nlet (mut a, b) = (1, 2); }", "write `let mut (a, b) = ...`", "fn main() { let mut (a, b) = (1, 2); a += b; println(a); }"),
    ("fn main() { let v = [1];\nfor (i, x) in v { } }", "a loop has one variable: write `for i in 0..len(v) { let x = v[i]; ... }`",
     "fn main() { let v = [1]; for i in 0..len(v) { let x = v[i]; println(i, x); } }"),
    ("fn main() {\nfor i in (0..3).rev() { } }", "a range only follows `in`: to count down, write `while i > 0 { i -= 1; ... }`",
     "fn main() { let mut i = 3; while i > 0 { i -= 1; println(i); } }"),
    ('fn main() { let s = str_from("abc");\nprintln(s[0..2]); }', "an index is one number: write `s.slice(from, to)` for a part of `s`",
     'fn main() { let s = str_from("abc"); let mut v = std::vec::empty(); v.push(1); println(s.slice(0, 2), v.slice(0, 1).len()); }'),
    ('fn main() { let s = str_from("abc"); let i = 1;\nprintln(s[i]); }', "write `s.byte(i)`",
     'fn main() { let s = str_from("abc"); let i = 1; println(s.byte(i)); }'),
    ("fn main() { match 1.5 {\n1.5 => println(1), _ => println(2) } }", "write `x if x == 1.5`",
     "fn main() { match 1.5 { x if x == 1.5 => println(1), _ => println(2) } }"),
    ("const TOP: i64 = 3; fn main() { match 3 {\nTOP => println(1), _ => println(2) } }", "write `x if x == TOP` for a constant, or `Enum::TOP` for a variant",
     "const TOP: i64 = 3; fn main() { match 3 { x if x == TOP => println(1), _ => println(2) } }"),
    ("fn main() { let mut n = 0; match 3 {\n3 => n += 1, _ => n = 5 } }", "an arm that assigns needs a block: `A => { n = 1; }`",
     "fn main() { let mut n = 0; match 3 { 3 => { n += 1; } _ => { n = 5; } } println(n); }"),
    ("fn main() { let mut n = 0;\nfor i in 0..3 invariant { n >= 0 } { n = n | i; } }", "only a `while` takes an `invariant`, and a function `requires` and `ensures`",
     "fn main() { let mut n = 0; let mut i = 0; while i < 3 invariant { n >= 0 } { n = 5; i += 1; } println(n); }"),
    ("struct P { x: i64 } fn main() { let x = 1;\nlet p = P { x }; }", "a literal gives each field a value: `P { x: x }`",
     "struct P { x: i64 } fn main() { let x = 1; let p = P { x: x }; println(p.x); }"),
    ("struct P { x: i64 } fn f(p: P) {\nlet P { mut x } = p; } fn main() { }", "write `let mut P { x } = ...`",
     "struct P { x: i64 } fn f(p: P) { let mut P { x } = p; x = x + 1; println(x); } fn main() { f(P { x: 1 }); }"),
    ("enum E { A(i64) } fn f(e: E) { match e {\nE::A(mut n) => println(n), } } fn main() { }", "a parameter or a name in a pattern cannot be `mut`: write `let mut m = n;` in the body",
     "enum E { A(i64) } fn f(e: E) { match e { E::A(n) => { let mut m = n; m += 1; println(m); } } } fn main() { f(E::A(1)); }"),
    ("fn main() {\nlet x = loop { break; }; }", "a loop gives no value: declare a variable before it, and assign to that",
     "fn main() { let mut x = 0; loop { x = 5; break; } println(x); }"),
    ("fn main() { loop {\nbreak 5; } }", "a loop gives no value: assign it to a variable from before the loop",
     "fn main() { let mut x = 0; loop { x = 5; break; } println(x); }"),
    ("fn main() { }\nmod shapes { fn f() { } }", "a module is a file of its own: `mod shapes;` loads `shapes.snru`", None),
    ("fn main() {\nfn f() { } }", "a function cannot be inside another: move it out, or write a closure", "fn main() { let f = || { println(1); }; f(); }"),
    ("fn main() {\nlet f = |x| x + 1; }", "write `|x: i64| -> i64 { x + 1 }`", "fn main() { let f = |x: i64| -> i64 { x + 1 }; println(f(1)); }"),
    ("fn main() {\nlet f = |x: i64| x + 1; }", "a closure has a block, and the type of its value: `|x: i64| -> i64 { x + 1 }`",
     "fn main() { let f = |x: i64| -> i64 { x + 1 }; println(f(1)); }"),
    ("fn main() { }\nfn f(v: &[i64]) { }", "there are no slices: take `&Vec<i64>`, or `&[i64; 3]` for an array",
     "use std::vec::Vec; fn f(v: &Vec<i64>) { } fn g(v: &[i64; 3]) { } fn main() { g(&[1, 2, 3]); f(&Vec::new()); }"),
    ("fn main() { }\nfn f<T>(x: T) where T: Copy { }", "write the bound with the name: `fn f<T: Show>(x: T)`",
     "trait Show { fn show(&self) -> i64; } fn f<T: Show>(x: T) { } fn main() { }"),
    ("struct W<T> { v: T } fn main() { }\nimpl<T: Show> W<T> { }", "leave out the bound: an `impl` has none", "struct W<T> { v: T } impl<T> W<T> { } fn main() { }"),
    ("fn main() { let x = 1;\nlet x = 2; }", "give this one another name", "fn main() { let x = 1; let y = 2; }"),
    ("fn f(s: &str) { } fn main() {\nf(\"a\"); }", "declare the parameter of `f` as `str`, which is a view already", 'fn f(s: str) { } fn main() { f("a"); }'),
    ("fn main() { }\nextern fn f(out: &mut i64) -> i32;", "take a `Ptr`, and pass `buffer_ptr(b)` with `let b: Buffer<i64> = buffer_filled(1, 0);`",
     "extern fn f(out: Ptr) -> i32; fn main() { let b: Buffer<i64> = buffer_filled(1, 0); println(f(buffer_ptr(b)), buffer_get(b, 0)); }"),
    ("fn main() { }\nextern fn f(xs: &std::vec::Vec<i64>) -> i32;", "take a `Ptr`, and pass `buffer_ptr(b)` of a `Buffer`", None),
    ("fn main() { }\nextern fn f(s: str) -> i32;", "take a `CStr`, and pass `cstr_from(text)`", 'extern fn f(s: CStr) -> i32; fn main() { println(f(cstr_from("a"))); }'),
    ("fn main() { }\nextern fn f() -> CStr;", "return a `Ptr`, and read it with `ptr_read_str(p)`", "extern fn f() -> Ptr; fn main() { println(ptr_read_str(f())); }"),
    ("struct P { x: i32 } fn main() { }\nextern fn f(p: &mut P) -> i32;", "declare it as `extern struct P`, and take `&P` or `&mut P`",
     "extern struct P { x: i32 } extern fn f(p: &mut P) -> i32; fn main() { let mut p = P { x: 1 }; println(f(&mut p), p.x); }"),
    ("fn f(v: &mut std::vec::Vec<i64>) { } fn main() { let mut v = std::vec::empty();\nf(v); }", "write `&mut v`",
     "fn f(v: &mut std::vec::Vec<i64>) { } fn main() { let mut v = std::vec::empty(); f(&mut v); }"),
    ('fn main() { let s = str_from("s");\nprintln(format("{} {}", 1, s)); }', 'write `f"1 {s}"`',
     'fn main() { let s = str_from("s"); println(f"1 {s}"); }'),
    ('fn main() { let s = "s";\nprintln(format("{} {}", [2.5, 1.5])); }', 'write `f"{2.5} {1.5}"`',
     'fn main() { println(f"{2.5} {1.5}"); }'),
]


def syntax():
    """What is said about Rust that there is none of, and that following it helps."""
    for wrong, hint, right in SYNTAX:
        got = errors("mod std;\n" + wrong + "\n", "hint").get(3)
        expect(wrong, hint, got and got[0])
        if right:
            expect(right, {}, errors("mod std;\n" + right + "\n"))


# What the programs of tests/fail that have to do with tasks, other languages and `extern type`
# are told, by line.
MESSAGES = {
    "async_changes_capture": [(4, "cannot mutate `n` in this closure: it has a copy, and the change would be lost; lend `n` in a block around the closure, `{ let r = &mut n; ... }`, and change `r` in it")],
    "async_closure": [(3, "expected `;`, found `:`; a closure is not `async`, and can wait as it is: `|x: i64| -> i64 { sleep_ms(x); x }`")],
    "async_contract": [(2, "an `async fn` cannot have contracts; put them on a function that it calls")],
    "async_decreases": [(2, "an `async fn` cannot have contracts; put them on a function that it calls")],
    "async_mixed_results": [(3, "return: expected `i64`, found `str`; use `str_parse_int(...)`")],
    "async_moved": [(5, "use of moved value `s`; the task at line 4, column 13 took it: lend it in a block around the task, `{ let r = &s; ... }`, and use `r` in it")],
    "async_no_std": [(1, "unresolved path `std::task::start`; add `mod std;` to the file with `main`")],
    "async_no_std_block": [(1, "unresolved path `std::task::start`; add `mod std;` to the file with `main`")],
    "async_outlives": [(3, "cannot return a value that holds a borrow of a local; `await` the task here, or give it a value of its own, such as `let own = str_from(text);`")],
    "async_outlives_local": [(6, "cannot return a value that holds a borrow of a local; `await` the task here, or give it a value of its own, such as `let own = str_from(text);`")],
    "async_python_contract": [(2, "an `async fn` cannot have contracts; put them on a function that it calls")],
    "async_reference": [(2, "the task of an `async fn` can outlive its caller, so `x` cannot be a reference; take the value itself")],
    "async_result_type": [(3, "return: expected `i64`, found `str`; use `str_parse_int(...)`")],
    "async_shared_change": [(7, "use of moved value `r`; the task at line 6, column 17 writes to it: `await` the task in a block of its own with the borrow, or change a `Shared` from `std::task`")],
    "async_thread": [(4, "cannot give `a` to a thread: tasks and what they share stay on the thread that made them; give the thread a value that it can own")],
    "async_unknown_result": [(3, "cannot infer type parameter `T` of `std::result::Maybe`; write it: `std::result::Maybe::No<T>()`")],
    "await_first": [(4, "expected `)`, found identifier `f`; write `x.await`, after what it waits for")],
    "await_number": [(4, "type `i64` has no methods; only a task, a thread and an object of Python or JavaScript can be awaited: leave out the `.await`, or start a task with `async { ... }`")],
    "await_twice": [(5, "use of moved value `a`; it was given away at line 4, column 13: lend it there with `&a`")],
    "channel_type": [(5, "argument 1 of `std::task::Channel<i64>::send`: expected `i64`, found `str`; use `str_parse_int(...)`")],
    "drop_method": [(2, "nothing calls `File::drop`, and no code of the program runs by itself when a value goes; write `extern type File { drop: fclose }` for a handle of C, or `std::task::finally(|| { ... }, || { x.drop(); })` around the work that uses it")],
    "drop_trait": [(2, "unknown trait `Drop`: no code of the program runs by itself when a value goes; write `extern type File { drop: fclose }` for a handle of C, or `std::task::finally(|| { ... }, || { x.drop(); })` around the work that uses it")],
    "extern_abi": [(1, "expected `fn`, `struct` or `type` after `extern`, found string literal; leave out the name of the ABI: `extern fn f(x: i64) -> i64;` is a function of C"), (1, "expected `{`, found `;`")],
    "extern_javascript": [(1, "expected `fn`, `struct` or `type` after `extern`, found identifier `javascript`; write `extern js fn`")],
    "extern_type_by_value": [(2, "extern `use_it` parameter `h`: only numbers, `bool`, `CStr`, `Ptr`, functions and references to an `extern struct` or `extern type` can cross the C boundary, found `Handle`; take `&Handle`, since Saanru keeps the value and frees it")],
    "extern_type_clone": [(5, "`Handle` cannot be cloned: only C knows what is in it; lend it with `&`, or say in its `extern type` which C function adds an owner, `clone: NAME`")],
    "extern_type_compared": [(3, "cannot compare values of type `Handle`; only C knows what is in it")],
    "extern_type_field": [(3, "struct `Handle` has no field `id`")],
    "extern_type_immutable": [(6, "cannot mutate `h`; declare it with `let mut`")],
    "extern_type_made": [(2, "only C makes a `Handle`; declare the function that returns it as `-> Handle`, or write `pointer as Handle`")],
    "extern_type_main_error": [(4, "`main` cannot fail with a `Handle`, which cannot be printed")],
    "extern_type_moved": [(7, "use of moved value `h`; it was given away at line 6, column 10: lend it there with `&h`")],
    "extern_type_moved_in_loop": [(6, "use of moved value `h`: an earlier iteration of the loop moved it; it was given away at line 6, column 26: lend it there with `&h`")],
    "extern_type_no_drop": [(1, "`extern type Handle` needs the C function that frees it; write `extern type Handle { drop: NAME }`, or use `Ptr` for what nobody has to free")],
    "extern_type_out_parameter": [(5, "cannot mutate `h`; declare it with `let mut`")],
    "extern_type_shown": [(3, "`println` cannot show a `Handle`; only C knows what is in an `extern type`")],
    "extern_type_struct_clone": [(6, "`Session` cannot be cloned: only C knows what is in it; lend it with `&`, or say in its `extern type` which C function adds an owner, `clone: NAME`")],
    "extern_type_thread": [(6, "cannot give `h` to a thread: a `Handle` stays on the thread that made it")],
    "extern_type_twice": [(1, "duplicate `drop`; an `extern type` has one")],
    "extern_type_unknown_key": [(1, "expected `clone` or `drop`, found `copy`")],
    "extern_unknown_language": [(1, "expected `fn`, `struct` or `type` after `extern`, found identifier `ruby`; code in a program can be `extern python`, `extern js` or `extern rust`")],
    "generic_method_types": [(5, "`A::same` expects 1 type argument(s), found 2"), (5, "cannot infer type parameter `T` of `A::none`; write it: `.none<T>(...)`"), (5, "argument 1 of `A::same<String>`: expected `String`, found `{integer}`; use `int_to_str(...)`")],
    "javascript_new": [(2, "expected `;`, found identifier `js`; write `X.new(...)`, as in `js::Date.new(0)`")],
    "javascript_no_end": [(1, "this code of JavaScript has no `}` that closes it")],
    "javascript_parameter_name": [(1, "`new` means something else in JavaScript; give the parameter another name"), (1, "`class` means something else in JavaScript; give the parameter another name")],
    "javascript_python_operator": [(2, "a `Js` has no counterpart in Python; give it a type of Saanru in between, as in `let text: String = x;`")],
    "javascript_question": [(5, "an error of JavaScript is a `String`; bind it with a type first, `let r: Result<T, String> = ...;`, and convert the error with `std::result::map_err`, or return a `Result<_, String>`, found `Bad`")],
    "javascript_thread": [(3, "cannot give `o` to a thread: a `Js` stays on the thread of `main`, the only one that can use JavaScript; give the thread a value of Saanru")],
    "javascript_triple": [(2, "expected expression, found `=`; write `==`, which is `===` for objects of JavaScript")],
    "named_argument": [(3, "only functions of Python and JavaScript have arguments with a name; write `2` without `b = `")],
    "named_argument_builtin": [(2, 'only functions of Python and JavaScript have arguments with a name; write `""` without `end = `')],
    "named_argument_first": [(2, "arguments with a name come after those without")],
    "named_argument_method": [(4, "only functions of Python and JavaScript have arguments with a name; write `2` without `by = `")],
    "named_argument_twice": [(2, "duplicate argument `a`")],
    "python_borrow": [(5, "Python may keep this, so it cannot use a borrow of a local")],
    "python_callback_types": [(2, "a `Shape` has no counterpart in Python, because it has variants with values; give it a struct, or one of the values")],
    "python_def": [(1, "expected `fn`, found identifier `def`; write `fn`, as for a function of Saanru: only what is between its braces is of the other language")],
    "python_dyn": [(4, "a `dyn Named` has no counterpart in Python")],
    "python_enum": [(3, "a `Shape` has no counterpart in Python, because it has variants with values; give it a struct, or one of the values"), (4, "a `Shape` has no counterpart in Python, because it has variants with values; give it a struct, or one of the values")],
    "python_field_of_number": [(3, "cannot access field `real` on `i64`")],
    "python_from_js": [(3, "a `Py` has no counterpart in JavaScript; give it a type of Saanru in between, as in `let text: String = x;`")],
    "python_import": [(1, "expected `fn`, `struct`, `mod` or `use`, found identifier `import`; write `use python::numpy as np;` for a module of Python, and `use node::fs;` or `use npm::lodash;` for one of JavaScript")],
    "python_is_none": [(3, "expected `{`, found identifier `is`; write `==`; `None` of Python is `()`")],
    "python_lend_array": [(4, "only the numbers in a `Vec` can be lent as `&mut` to another language, found `[i64; 2]`")],
    "python_lend_immutable": [(8, "cannot mutate `v`; declare it with `let mut`")],
    "python_lend_texts": [(5, "only the numbers in a `Vec` can be lent as `&mut` to another language, found `std::vec::Vec<String>`")],
    "python_match": [(2, "a value of Python needs a type to match on; write `let x: i64 = python::int(1);`, or `Maybe<i64>` when it can be nothing")],
    "python_no_end": [(1, "this code of Python has no `}` that closes it")],
    "python_no_source": [(1, "expected where Python has the function, such as `= numpy.mean;`, or its code in `{ }`, found `;`")],
    "python_opaque": [(3, "a `Handle` has no counterpart in Python: only C knows what is in it")],
    "python_parameter_name": [(1, "`lambda` means something else in Python; give the parameter another name")],
    "python_power": [(2, "expected expression, found `*`; there is no `**`: write `pow(x, y)`, or `python::pow(x, y)` for objects")],
    "python_question": [(6, "an error of Python is a `String`; bind it with a type first, `let r: Result<T, String> = ...;`, and convert the error with `std::result::map_err`, or return a `Result<_, String>`, found `i64`")],
    "python_question_nowhere": [(2, "`?` expected a `Result` or `Maybe` from `std::result`, found `Py`")],
    "python_reference_result": [(1, "`f`: returning a reference (or a struct that holds one) is not supported yet")],
    "python_result_shape": [(5, "a `Ptr` has no counterpart in Python")],
    "python_slice": [(2, "expected `]`, found `:`; write `x[python::slice(1, 2)]` for an object of Python, and `x.slice(1, 2)` for a text or a `Vec`")],
    "python_thread": [(3, "cannot give `o` to a thread: a `Py` stays on the thread that made it; give the thread a value of Saanru, and let it `use` the module itself")],
    "python_to_function": [(2, "a `fn(i64) -> i64` has no counterpart in Python; keep the object, and call that")],
    "python_to_str": [(2, "`let x`: expected `str`, found `String`; a `str` cannot own text, declare it as `String`"), (3, "a `str` has no counterpart in Python: it cannot own text; take a `String`")],
    "python_type_name": [(1, "unknown type `PyObject`; use `Py`")],
    "python_type_parameter": [(2, "a `Shape` has no counterpart in Python, because it has variants with values; give it a struct, or one of the values")],
    "python_unpack": [(2, "expected `in`, found `,`; a loop has one variable: write `for i in 0..len(v) { let x = v[i]; ... }`, or `for pair in d.items() { ... pair[0] ... }`")],
    "rust_async_lent": [(1, "the task of an `async fn` can outlive its caller, so `x` cannot be a reference; leave out `async`, and the call waits while other tasks go on")],
    "rust_change_tuple": [(1, "Rust cannot change a `(i64, i64)` where it is; take the value and return a new one")],
    "rust_function_kept": [(1, "a `fn(i64) -> i64` has no counterpart in Rust here; only a parameter can be a function")],
    "rust_holds_lent": [(3, "a `Pair` with a value of Rust in it cannot be lent; lend that value alone, or give the whole away")],
    "rust_itself": [(5, "a `Tree` has no counterpart in Rust, because it contains itself")],
    "rust_no_crate_path": [(2, "expected a path that begins with a crate, such as `libm::hypot`, found `twice`; call what is in the program in braces: `{ twice(x) }`")],
    "rust_opaque_c": [(2, "a `File` has no counterpart in Rust: only C knows what is in it")],
    "rust_returns_view": [(2, "`one`: returning a reference (or a struct that holds one) is not supported yet"), (1, "a `str` does not own what Rust returns; return the value, such as a `String`"), (2, "a `&i64` does not own what Rust returns; return the value, such as a `String`")],
    "rust_type_moved": [(6, "use of moved value `b`; it was given away at line 6, column 17: lend it there with `&b`")],
    "rust_type_used": [(7, "`println` cannot show a `Bag`; only Rust knows what is in it; give the type a method `to_string(&self) -> String`"), (8, "cannot compare values of type `Bag`; only Rust knows what is in it"), (9, "cannot hash a `Bag`: a key of a `Map` or an element of a `Set` is made of whole numbers, `bool` and text, also in tuples, arrays, structs and enums"), (10, "`Bag` cannot be cloned: only Rust knows what is in it; lend it with `&`, or give it the method: `extern rust fn clone(&self) -> Bag { Clone::clone(self) }`"), (12, "`Two` cannot be cloned: only Rust knows what is in it; lend it with `&`, or make a new one from its parts"), (13, "type `Bag` has no method `size`"), (14, "use of moved value `b`; the closure at line 13, column 11 took it: lend it in a block around the closure, `{ let r = &b; ... }`, and use `r` in it"), (14, "a `Bag` has no counterpart in Python: only Rust knows what is in it"), (13, "cannot give `b` to a thread: a `Bag` stays on the thread that made it")],
    "rust_wide_tuple": [(1, "a `(i64, i64, i64, i64, i64, i64, i64)` has no counterpart in Rust; six values are the most in a tuple")],
    "use_names_empty": [(2, "the braces are empty; name what is used")],
    "use_names_star": [(2, "a path ends in one name; write `use std::result::{A, B};`")],
    "use_names_unknown": [(2, "unresolved import `std::result::Resul`; did you mean `std::result::Result`?")],
    "use_quoted": [(1, 'this needs a name to use it by; write `use npm::"@scope/name" as NAME;`')],
    "use_unknown": [(1, "unresolved import `numpy`; write `mod numpy;` for a file of the program, `use python::numpy;` for Python, `use npm::numpy;` for JavaScript, or `use rust::numpy;` for Rust")],
    "ui_icon": [(9, "there is no icon `trsh`; did you mean `trash`?"), (10, "there is no icon `no-such-thing`; name a folder with SVG files in `saanru.toml`: `[ui]`, `icons = \"src/icons\"`"), (11, "there is no icon `../secret`; a name has letters, digits, `-`, `_` and `.` in it"), (12, "`icon` takes its name as a text, or an `if` or `match` that gives texts: the compiler has to see them all; write `icon(if m.done { \"check\" } else { \"x\" })`"), (13, "`icon` needs its name; write `icon(...)`"), (14, "`icon` takes no block; nothing can be in it"), (15, "`icon` has no property `src`; it has `name`, `label`, `hidden`, `tip`, `on_key`, `on_drop`, `on_pointer`, `on_hover`, `on_focus`, `on_scroll`, `on_frame`, `class`, `style`, and those of CSS such as `width`"), (16, "`button` needs a `text` in it or a `label`, which is what a screen reader says; write `label = \"...\"`"), (17, "`button` needs a `text` in it or a `label`, which is what a screen reader says; write `label = \"...\"`"), (18, "`image` needs a `label`, which is what a screen reader says; write `label = \"...\"`, or `label = \"\"` for one that says nothing new"), (19, "`image` needs its src; write `image(...)`"), (20, "`object_fit`: `stretch` is not supported; there is `fill`, `contain`, `cover`, `none` and `scale-down`"), (21, "`object_position`: `middle` is no length or number")],
    "ui_image": [(9, "an `image` takes a path, which is a text, or a `std::ui::Picture`, not `i64`; it is one of those in the lines 9, 10")],
    "ui_effects": [(31, "`view` shows the model and must not do more, but `file_append` uses files, which `Log::write` calls; do that in `update`"), (33, "`view` shows the model and must not do more, but `clock_ms` is different each time; do that in `update`"), (34, "`view` shows the model and must not do more, but `println` prints, which `deeper` calls; do that in `update`"), (37, "`view` shows the model and must not do more, but `rand_i64` is different each time, which `Dice::next` calls; do that in `update`"), (38, "`view` shows the model and must not do more, but `abs` is no function of Saanru; do that in `update`"), (40, "`view` shows the model and must not do more, but `file_read` uses files; do that in `update`"), (41, "`view` shows the model and must not do more, but `print` prints; do that in `update`"), (49, "this closure shows the model and must not do more, but `print` prints; do that in `update`")],
    "ui_on_key": [(7, "`on_key` takes a function; write `on_key = |k: Key| -> Maybe<Msg> { ... }`, which gives `Maybe::No` for other keys")],
    "ui_on_key_type": [(7, "what `on_key` gives: expected `std::result::Maybe<Msg>`, found `Msg`")],
    "ui_list": [(7, "`list` needs the height of each row; write `row_height = 32`, in pixels"), (9, "`list` takes one `for` with its rows, and before that only the header above them; put other elements above or below the `list`"), (10, "`list` takes one `for` with its rows, and before that only the header above them; put other elements above or below the `list`"), (11, "`column` has no property `row_height`; it has `gap`, `padding`, `label`, `hidden`, `tip`, `on_key`, `on_drop`, `on_pointer`, `on_hover`, `on_focus`, `on_scroll`, `on_frame`, `class`, `style`, and those of CSS such as `width`"), (12, "`header` of a `list` takes a function that says which rows are headers, `header = |i: i64| -> bool { ... }`; one above all rows stands in the block, before the `for`"), (13, "`list` takes one `for` with its rows, and before that only the header above them; put other elements above or below the `list`")],
    "ui_controls": [(9, "`slider` needs a `label`, which is what a screen reader says; write `label = \"...\"`"), (10, "`progress` needs a `label`, which is what a screen reader says; write `label = \"...\"`"), (12, "`progress` has no property `on_change`; it has `value`, `max`, `label`, `hidden`, `tip`, `on_key`, `on_drop`, `on_pointer`, `on_hover`, `on_focus`, `on_scroll`, `on_frame`, `class`, `style`, and those of CSS such as `width`"), (13, "`tab` needs a `text` in it or a `label`, which is what a screen reader says; write `label = \"...\"`"), (13, "`tab` has no property `checked`; it has `selected`, `disabled`, `label`, `hidden`, `tip`, `on_click`, `on_key`, `on_drop`, `on_pointer`, `on_hover`, `on_focus`, `on_scroll`, `on_frame`, `class`, `style`, and those of CSS such as `width`"), (14, "`item` has no property `tip`; the system shows it, and it has `text`, `icon`, `shortcut`, `checked`, `disabled`, `on_click`"), (15, "`window` has no property `tip`; give one to an element in it")],
    "ui_controls_types": [(13, "`tip`: expected `str`, found `i64`; use `int_to_str(...)`"), (14, "`selected`: expected `bool`, found `i64`"), (10, "a `slider` sends an `i64` or an `f64`, not `String`; it is one of those in the lines 10, 12"), (10, "the numbers of a `slider` and a `progress` are an `i64` or an `f64`, not `String`; it is one of those in the lines 10, 11")],
    "ui_hears": [(7, "`std::ui::is_dark()` can only be asked in a function or closure that gives a `Ui`; hand on to others what it says"), (7, "`std::ui::has_mouse()` can only be asked in a function or closure that gives a `Ui`; hand on to others what it says"), (7, "`std::ui::text_size()` can only be asked in a function or closure that gives a `Ui`; hand on to others what it says"), (11, "`on_pointer` takes a function; write `on_pointer = |p: Pointer| -> Maybe<Msg> { ... }`, which gives `Maybe::No` for what it does not take"), (12, "`column` has no property `on_poiner`; it has `gap`, `padding`, `label`, `hidden`, `tip`, `on_key`, `on_drop`, `on_pointer`, `on_hover`, `on_focus`, `on_scroll`, `on_frame`, `class`, `style`, and those of CSS such as `width`"), (13, "`item` has no property `on_hover`; the system shows it, and it has `text`, `icon`, `shortcut`, `checked`, `disabled`, `on_click`"), (14, "`column` has no property `show`; it has `gap`, `padding`, `label`, `hidden`, `tip`, `on_key`, `on_drop`, `on_pointer`, `on_hover`, `on_focus`, `on_scroll`, `on_frame`, `class`, `style`, and those of CSS such as `width`"), (18, "`std::ui::less_motion()` can only be asked in a function or closure that gives a `Ui`; hand on to others what it says")],
    "ui_hears_types": [(12, "`show`: expected `i64`, found `str`; use `str_parse_int(...)`"), (9, "what `on_pointer` gives: expected `std::result::Maybe<Msg>`, found `Msg`"), (10, "payload 1 of `Msg::At`: expected `f64`, found `std::ui::Scroll`"), (11, "the message of an event: expected `Msg`, found `{integer}`"), (13, "`show`: expected `str`, found `i64`; use `int_to_str(...)`")],
    "ui_look": [(9, "`column` has no property `widht`; it has `gap`, `padding`, `label`, `hidden`, `tip`, `on_key`, `on_drop`, `on_pointer`, `on_hover`, `on_focus`, `on_scroll`, `on_frame`, `class`, `style`, and those of CSS such as `width`"), (10, "`width`: `3px` is no length or number"), (12, "`color` takes a color: `rgb(0x1e293b)`, `rgba(0x1e293b80)`, or a text such as `\"white\"`"), (13, "`color` takes a color: `rgb(0x1e293b)`, `rgba(0x1e293b80)`, or a text such as `\"white\"`"), (14, "`display` takes a text, such as `display = \"...\"`, or an `if` or `match` that gives texts"), (15, "`position`: `fixed` is not supported; there is `relative`, `absolute` and `sticky`"), (16, "`rem` takes a constant; compute the pixels instead, 16 for each `rem`"), (17, "`class` takes a text, or an `if` or `match` that gives texts: the compiler has to see them all; write `class = if m.done { \"opacity-50\" } else { \"\" }`"), (18, "`class` takes a text, or an `if` or `match` that gives texts: the compiler has to see them all; write `class = if m.done { \"opacity-50\" } else { \"\" }`"), (19, "`column` has no property `float`; it has `gap`, `padding`, `label`, `hidden`, `tip`, `on_key`, `on_drop`, `on_pointer`, `on_hover`, `on_focus`, `on_scroll`, `on_frame`, `class`, `style`, and those of CSS such as `width`"), (20, "`background`: `url(https://x.org/a.png)` is no file of the program; write the path of a picture, which goes into it"), (21, "`padding`: it takes one to four values"), (23, "no CSS has a class `p-4`; name the file that has it in `saanru.toml`: `[ui]`, `styles = [\"src/app.css\"]`"), (24, "`transform`: `matrix()` takes six numbers"), (25, "`animation`: no CSS has `@keyframes spin`"), (26, "`filter`: a number needs a unit here, such as `px`")],
    "ui_look_types": [(7, "`opacity`: expected `f64`, found `i64`; convert with `as f64`"), (8, "`width`: expected `i64`, found `f64`; convert with `as i64`"), (9, "`style`: expected `std::ui::Style`, found `i64`"), (10, "`padding_left`: expected `i64`, found `str`; use `str_parse_int(...)`"), (11, "`background`: expected `i64`, found `f64`; convert with `as i64`")],
    "ui_loop": [(6, "unexpected `while` in `ui { }`; it has elements, `if`, `match`, `for` and `let`")],
    "ui_misuse": [(11, "a `Ui` cannot be kept; it is only the result or a parameter of a function"), (16, "`later` gives a `Ui`, so it cannot be `async`; load what it shows in a task, and keep that in the model"), (18, "`half` has to end with a `ui { }`, or another `Ui`, on every path"), (23, "`plain` gives a `Ui`, which can only stand between elements, or be the result of a function"), (25, "`color` takes a color: `rgb(0x1e293b)`, `rgba(0x1e293b80)`, or a text such as `\"white\"`"), (25, "no CSS has a class `p-4`; name the file that has it in `saanru.toml`: `[ui]`, `styles = [\"src/app.css\"]`"), (25, "`text` takes 1 argument(s) without a name; its properties are written `name = value`"), (26, "`text` needs its text; write `text(...)`"), (27, "`text` takes no block; nothing can be in it"), (28, "`input` needs a `label`, which is what a screen reader says; write `label = \"...\"`"), (29, "`checkbox` needs a `label`, which is what a screen reader says; write `label = \"...\"`"), (30, "`button` needs a `text` in it or a `label`, which is what a screen reader says; write `label = \"...\"`"), (31, "`button` needs a `text` in it or a `label`, which is what a screen reader says; write `label = \"...\"`"), (32, "`number` is no element, and no function that returns a `Ui`; there are `column`, `row`, `grid`, `stack`, `scroll`, `list`, `dialog`, `window`, `text`, `button`, `input`, `textarea`, `checkbox`, `icon`, `image`, `select`, `menu`, `item`, `separator`, `canvas`, `slider`, `progress`, `tabs`, `tab`, `tray`"), (33, "`missing` is no element, and no function that returns a `Ui`; there are `column`, `row`, `grid`, `stack`, `scroll`, `list`, `dialog`, `window`, `text`, `button`, `input`, `textarea`, `checkbox`, `icon`, `image`, `select`, `menu`, `item`, `separator`, `canvas`, `slider`, `progress`, `tabs`, `tab`, `tray`"), (34, "`m` is no `Ui`; an element that shows it is `text(m)`"), (35, "a text is no element; write `text(\"...\")`"), (36, "this is no `Ui`; an element, a component or `ui { }` has to stand here"), (37, "`card` needs its argument `title`"), (38, "`card` takes 3 argument(s)"), (38, "a text is no element; write `text(\"...\")`"), (39, "`card` has no parameter `heading`; it has `title`, `note`, `inside`"), (40, "`plain` takes no block; it has no parameter of the type `Ui`"), (41, "duplicate argument `title` of `plain`"), (42, "a `ui { }` cannot stand in another one; its elements can, without the `ui { }` around them"), (44, "`m` is already declared outside of this `for`, which needs it; give this one another name"), (50, "`ui { }` can only be the result of a function or closure that returns a `Ui<M>`; write that type behind `->`"), (51, "`text` is an element, which stands in a `ui { }`; write `ui { text(...) }`")],
    "ui_canvas": [(4, "`bleu` is no color that is supported"), (6, "`color` takes a text in the program, or an `if` or `match` that gives texts: the compiler has to see them all; for a color that is computed there are `rgb`, `rgba` and `hsl`"), (11, "`canvas` needs what it draws; write `canvas(width = 300, height = 80, draw = |c: &mut Canvas| { ... })`"), (12, "`canvas` has no size of its own; write `width = 300, height = 80`, or give it a `class` that says it"), (13, "`draw` takes a function; write `draw = |c: &mut Canvas| { ... }`, or the name of one that takes a `&mut Canvas`"), (14, "`canvas` needs what it draws; write `canvas(width = 300, height = 80, draw = |c: &mut Canvas| { ... })`"), (14, "`canvas` takes no block; nothing can be in it"), (16, "a color is written `rgb(0xff0000)`, or as in CSS: `\"#ff0000\"`"), (17, "`light-dark(red, blue)` is no color that is supported"), (18, "`currentColor` is no color by itself; write one such as `#3b82f6`"), (19, "`var(--none)` is no color by itself; write one such as `#3b82f6`"), (21, "`text` has no property `draw`; it has `text`, `label`, `hidden`, `tip`, `on_key`, `on_drop`, `on_pointer`, `on_hover`, `on_focus`, `on_scroll`, `on_frame`, `class`, `style`, and those of CSS such as `width`")],
    "ui_canvas_types": [(9, "`draw`: expected `fn(&mut std::ui::Canvas) -> ()`, found `fn(i64) -> ()`"), (11, "`std::ui::Canvas::rect` expects 5 argument(s), found 4; it is `rect(x: f64, y: f64, width: f64, height: f64, color: &std::ui::Color)`"), (12, "argument 3 of `std::ui::Canvas::rect`: expected `f64`, found `str`; use `str_parse_float(...)`"), (13, "argument 1 of `std::ui::Canvas::fill`: expected `std::ui::Color`, found `i64`"), (14, "type `std::ui::Canvas` has no method `square`")],
    "ui_component_types": [(15, "argument 2 of `how`: expected `i64`, found `str`; use `str_parse_int(...)`"), (20, "argument 1 of `row`: expected `&Task`, found `non-reference`; write `&t`"), (21, "argument 2 of `row`: expected `i64`, found `str`; use `str_parse_int(...)`"), (22, "argument 1 of `card<Msg>`: expected `&Task`, found `non-reference`; write `&t`"), (23, "argument 1 of `small`: expected `&Part`, found `non-reference`; write `&p`")],
    "ui_syntax": [(6, "unexpected `;`; elements have none between them")],
    "ui_types": [(15, "`gap`: expected `i64`, found `String`; use `str_parse_int(...)`"), (14, "`text`: expected `str`, found `i64`; use `int_to_str(...)`"), (16, "`checked`: expected `bool`, found `i64`"), (17, "the message of an event: expected `Msg`, found `{integer}`"), (18, "payload 1 of `Msg::Pick`: expected `i64`, found `str`; use `str_parse_int(...)`"), (19, "payload 1 of `Msg::Pick`: expected `i64`, found `String`; use `str_parse_int(...)`"), (20, "struct `Model` has no field `name`"), (21, "len expects an array, Vec or str, found `i64`"), (28, "argument 3 of `std::ui::test::open<Model, Msg>`: expected `fn(&Model) -> Ui<Msg>`, found `fn(&Model) -> Ui<i64>`"), (29, "argument 2 of `std::ui::test::open<i64, Msg>`: expected `fn(&mut i64, Msg) -> ()`, found `fn(&mut Model, Msg) -> ()`"), (29, "argument 3 of `std::ui::test::open<i64, Msg>`: expected `fn(&i64) -> Ui<Msg>`, found `fn(&Model) -> Ui<Msg>`")],
    "ui_tray": [(9, "a `tray` can only stand at the outermost level of the `ui { }` of the main window, also in an `if`, `match` or `for` there; write `ui { column { ... } tray(\"Name\") { ... } }`"), (10, "`tray` cannot stand in a menu, which the system shows; there are `item`, `menu` and `separator`, also in an `if`, `match` or `for`"), (11, "a `tray` can only stand at the outermost level of the `ui { }` of the main window, also in an `if`, `match` or `for` there; write `ui { column { ... } tray(\"Name\") { ... } }`"), (12, "`text` cannot stand in a menu, which the system shows; there are `item`, `menu` and `separator`, also in an `if`, `match` or `for`"), (13, "`tray` has no property `shortcut`; the system shows it, and it has `label`, `icon`, `on_click`"), (13, "`tray` has no property `tip`; the system shows it, and it has `label`, `icon`, `on_click`"), (14, "there is no icon `no such icon`; a name has letters, digits, `-`, `_` and `.` in it")],
    "ui_window": [(9, "`window` needs its title; write `window(...)`"), (11, "a `window` can only stand at the outermost level of a `ui { }`, also in an `if`, `match` or `for` there; write `ui { column { ... } window(\"Title\") { ... } }`"), (12, "a `window` can only stand at the outermost level of a `ui { }`, also in an `if`, `match` or `for` there; write `ui { column { ... } window(\"Title\") { ... } }`"), (15, "a `window` can only stand at the outermost level of a `ui { }`, also in an `if`, `match` or `for` there; write `ui { column { ... } window(\"Title\") { ... } }`"), (16, "a `window` can only stand at the outermost level of a `ui { }`, also in an `if`, `match` or `for` there; write `ui { column { ... } window(\"Title\") { ... } }`"), (18, "a `window` can only stand at the outermost level of a `ui { }`, also in an `if`, `match` or `for` there; write `ui { column { ... } window(\"Title\") { ... } }`"), (19, "`window` has no property `hidden`; it is there as long as the view has it, so put it in an `if`"), (20, "`window` has no property `label`; a screen reader says its title"), (20, "`window` has no property `max_width`; the user can make it as large as the screen, or with `resizable = false` not change it"), (21, "`width` of a `window` is a whole number of pixels; write `width = 320`"), (21, "`height` of a `window` is a whole number of pixels; write `height = 320`"), (21, "`min_width` of a `window` is a whole number of pixels; write `min_width = 320`"), (22, "`window` has no property `on_click`; it has `title`, `width`, `height`, `min_width`, `min_height`, `glass`, `has_title_bar`, `resizable`, `gap`, `padding`, `on_close`, `on_key`, `on_drop`, `on_pointer`, `on_hover`, `on_focus`, `on_scroll`, `on_frame`, `class`, `style`, and those of CSS such as `width`"), (23, "`window` takes 1 argument(s) without a name; its properties are written `name = value`"), (24, "`item` can only stand in a `menu` or a `select`"), (25, "`window` cannot stand in a menu, which the system shows; there are `item`, `menu` and `separator`, also in an `if`, `match` or `for`")],
    "ui_unnamed_type": [(4, "unknown type `Ui`; add `use std::ui::Ui;`")],
}


def messages():
    """Each of these programs gets just these messages."""
    folder = SRC.parent / "tests/fail"
    for name, wants in MESSAGES.items():
        found = errors((folder / f"{name}.snru").read_text())
        expect(name, sorted(wants), sorted((line, text) for line, texts in found.items() for text in texts))


MESSAGES.update({
    "map_float_key": [(9, "`std::map::Map<Shape, i64>::insert` is not for this type: cannot hash a `Shape`: a key of a `Map` or an element of a `Set` is made of whole numbers, `bool` and text, also in tuples, arrays, structs and enums")],
    "variant_function": [
        (5, "`Error::Io` needs 1 payload value(s)"),
        (7, "argument 1 of `std::result::Result<i64, i64>::map_err<Error>`: expected `fn(i64) -> Error`, found `fn(String) -> Error`"),
        (8, "argument 1 of `give`: expected `fn(i64) -> Error`, found `fn(String) -> Error`"),
        (9, "argument 1 of `give`: expected `fn(i64) -> Error`, found `Error`"),
    ],
    "vec_no_equal": [
        (7, "`std::vec::Vec<Album>::contains` is not for this type: cannot compare values of type `Album`; compare the lengths, and the elements in a loop"),
        (8, "`std::vec::Vec<Album>::sort` is not for this type: cannot order `Album` and `Album`; write `sort_by(|a: &T, b: &T| -> bool { ... })`, which says whether `a` comes before `b`"),
        (9, "`std::vec::Vec<Album>::dedup` is not for this type: cannot compare values of type `Album`; compare the lengths, and the elements in a loop"),
    ],
})


PYTHON, NODE = "the interpreter has no Python", "the interpreter has no JavaScript"
# Paths with a name of another language in them: a module `python.snru` or none, the program,
# and what the interpreter prints, or why it stops.
PATHS = [
    ("", "fn main() { println(python::abs(-1)); }", PYTHON),
    ("", "fn main() { println(js::Math.abs(-1)); }", NODE),
    ("", "use node::path; fn main() { println(path.sep); }", NODE),
    ("", "use npm::left_pad; fn main() { println(left_pad(1)); }", NODE),
    ("", 'use npm::"@scope/name" as thing; fn main() { println(thing); }', NODE),
    ("", "use python::math; fn main() { println(math.pi); }", PYTHON),
    ("", "use python::math; fn main() { println(math::pi); }", PYTHON),
    ("", "use python::math::sqrt as root; fn main() { println(root(4.0)); }", PYTHON),
    # What the program has itself comes first.
    ("", "use python::math; fn main() { let math = 5; println(math + 1); }", "6"),
    ("", "use python::math; fn main() { for math in 0..2 { print(math); } }", "01"),
    ("", "use python::math; fn main() { let f = |math: i64| -> i64 { math }; println(f(1) + 1); }", "2"),
    ("", "use python::math; fn twice(math: i64) -> i64 { math * 2 } fn main() { println(twice(4)); }", "8"),
    ("", "use python::abs; fn main() { println(abs(-1)); }", PYTHON),
    ("", "use python::math; fn math(x: i64) -> i64 { x } fn main() { println(math(1) + 1); }", "2"),
    ("", "struct python { x: i64 } impl python { fn abs(x: i64) -> i64 { x } } fn main() { println(python::abs(-1)); }", "-1"),
    ("", "enum js { Math, Date } fn main() { match js::Math { js::Math => println(1), js::Date => println(2) } }", "1"),
    ("", "struct Py { x: i64 } fn main() { let p: Py = Py { x: 1 }; println(p.x); }", "1"),
    ("", "fn same<Js>(x: Js) -> Js { x } fn main() { println(same(1) + 1); }", "2"),
    # A function has nothing inside, so the path goes on to Python.
    ("", "fn python(x: i64) -> i64 { x } fn main() { println(python(1), python::abs(-1)); }", PYTHON),
    # A module of that name.
    ("fn abs(x: i64) -> i64 { 100 + x }", "mod python; fn main() { println(python::abs(1)); }", "101"),
    ("fn abs(x: i64) -> i64 { 100 + x }", "mod python; use python::abs as far; fn main() { println(far(1), abs(-1)); }", "101 1"),
    ("fn abs(x: i64) -> i64 { 100 + x }", "fn main() { println(python::abs(1)); }", PYTHON),
    ("struct Map { x: i64 }", "mod python; fn main() { let m: python::Map = python::Map { x: 7 }; println(m.x); }", "7"),
]


def paths():
    """What a path with `python`, `js`, `node` or `npm` in it leads to."""
    for module, text, want in PATHS:
        Path("python.snru").write_text(module)
        Path("case.snru").write_text(text + "\n")
        run = subprocess.run([SAANRU, "run", "--interp", "case.snru"], capture_output=True, text=True, timeout=600)
        why = re.search(r"the interpreter has no \w+", run.stderr)
        expect(text, want, why.group() if why else (run.stdout + run.stderr).strip())
    Path("python.snru").unlink()
    Path("python.snru").write_text("fn abs(x: i64) -> i64 { x }")
    expect("a name that the module lacks", ["unresolved path `python::sqrt`"], errors("mod python;\nfn main() { println(python::sqrt(4)); }\n").get(2))
    Path("python.snru").unlink()
    for text, want in [
        ("use python;", "unresolved import `python`; name what you want from it, as in `use python::NAME;`"),
        ("fn f(x: python::Foo) { }", "unresolved path `python::Foo`; every object of Python has the type `Py`"),
        ("fn f(x: npm::react::Foo) { }", "unresolved path `npm::react::Foo`; every object of JavaScript has the type `Js`"),
        ("use numpy::linalg;", "unresolved import `numpy::linalg`; write `mod numpy;` for a file of the program, `use python::numpy::linalg;` for Python, `use npm::numpy::linalg;` for JavaScript, or `use rust::numpy::linalg;` for Rust"),
    ]:
        expect(text, [want], errors(f"fn main() {{ }}\n{text}\n").get(2))


def repairs():
    """The suggested change still works with other calls and fields alongside it."""
    Path("catalog.snru").write_text("fn ascii_count(value: i64) -> i64 { value }\n")
    miss = "println(catalog::ascii_cout(4));"
    for other in ("", "println(catalog::ascii_count(1)); "):
        use = "mod catalog;\nfn main() { " + other + miss + " }\n"
        expect("qualified typo with " + repr(other),
               {2: ["unresolved path `catalog::ascii_cout`; did you mean `catalog::ascii_count(value: i64) -> i64`?"]},
               errors(use))
        expect("qualified repair", {}, errors(use.replace("ascii_cout", "ascii_count")))
    Path("catalog.snru").unlink()
    source = ("struct Config { prefix: String, command: String }\n"
              "fn config(text: str) -> Config {\n"
              '    Config { prefix: str_from("x"), command: text }\n'
              '}\nfn main() { println(config("a").command); }\n')
    expect("name of the field to repair", {3: ["struct field `command`: expected `String`, found `str`; use `str_from(...)`"]}, errors(source))
    expect("field diagnostic code", {3: ["E_TYPE_MISMATCH"]}, errors(source, "code"))
    expect("field initializer position", {3: [46]}, errors(source, "col"))
    expect("applying the field hint", {}, errors(source.replace("command: text", "command: str_from(text)")))


def main():
    for check in (signatures, other_languages, closest, counts, inside, places, templates, syntax, messages, paths, repairs):
        check()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        os.chdir(tmp)
        main()
    for f in failures:
        print("FAIL (names) " + f)
    print(f"names: {checks - len(failures)} of {checks} checks passed")
    sys.exit(bool(failures))
