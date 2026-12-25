#!/usr/bin/env python3
"""What the compiler says instead of what was written: a wrong name gets the closest
ones with their signatures, a name from another language what to write here, and a
collection whose uses disagree both places. The signatures of the builtins and every
piece of advice are compiled as well. names_test.py [KRAIT]"""
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

KRAIT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/krait")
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
    with open("case.kr", "w") as f:
        f.write(text)
    out = subprocess.run([KRAIT, "check", "--json", "case.kr"], capture_output=True, text=True, timeout=60).stdout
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
        result = {"number": "i64", "T": "i64", "V": "i64", "Buffer<T>": "Buffer<i64>"}.get(ret, ret)
        start = "let mut b: Buffer<i64> = buffer_filled(2, 0); " if "b" in args else ""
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
    "number": ("let n = 3; ", "n."),
}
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
    "fn fs::read_dir": 'for name in list_dir(".").lines() { println(name); }',
    "fn io::stdin": "println(read_line(), stdin_read_all());",
    "fn io::read_to_string": "println(stdin_read_all());",
    "fn thread::spawn": 'let t = spawn(|| { println("a"); }); join(t);',
    "fn thread::sleep": "sleep_ms(1);",
    "fn Instant::now": "println(monotonic_ms());",
    "fn cmp::max": "println(max(1, 2));",
    "fn cmp::min": "println(min(1, 2));",
    "fn panic": 'assert(false, "message");',
    "fn assert_eq": 'assert(1 == 1, "message");',
    "fn eprintln": 'println("a");',
    "fn to_string": "println(int_to_str(1), float_to_str(1.5));",
    "fn int": 'println(str_parse_int("1"), 1.5 as i64);',
    "fn float": 'println(str_parse_float("1.5"), 1 as f64);',
    "fn round": "println(float_to_str(2.345, 2), floor(2.5 + 0.5));",
    "fn length": "println(len([1]));",
    "fn substr": 'println(str_slice("abc", 0, 1));',
    "fn range": "for i in 0..3 { println(i); }",
    "String to_uppercase": "println(s.upper());",
    "String to_lowercase": "println(s.lower());",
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
    "array push": "let mut v = std::vec::empty(); v.push(1);",
    "Vec append": "v.push(2); let w = std::vec::new(1, 0); v.extend(&w);",
    "Vec length": "println(v.len());",
    "Vec swap": "let i = 0; let j = 0; let x = v[i]; v[i] = v[j]; v[j] = x;",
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
    "Maybe is_some": "println(std::result::is_yes(&m));",
    "Maybe is_none": "println(!std::result::is_yes(&m));",
    "Maybe ok_or": 'let r = std::result::ok_or(m, "error");',
    "Maybe unwrap": "match m { std::result::Maybe::Yes(x) => println(x), std::result::Maybe::No => println(0) }",
    "Result is_ok": "println(std::result::is_ok(&r));",
    "Result is_err": "println(!std::result::is_ok(&r));",
    "Result map_err": "let q = std::result::map_err(r, |e: str| -> i64 { return str_len(e); });",
    "Result unwrap": "match r { std::result::Result::Ok(x) => println(x), std::result::Result::Err(e) => println(e) }",
    "number to_string": "println(int_to_str(n), float_to_str(1.5));",
    "number round": "println(float_to_str(2.345, 2), floor(2.5 + 0.5));",
    "number powi": "println(pow(2.0, 3.0));",
    "number wrapping_mul": "let h = 5; println((h * 31) & 0xFFFFFFFF);",
    "use collections::HashMap": "use std::map::Map; fn main() { let m = Map::new(); println(m.len()); }",
    "use collections::HashSet": "use std::set::Set; fn main() { let s = Set::new(); println(s.len()); }",
    "macro println": 'println(1, 2); println(format("{} is {}", [str_from("a"), str_from("b")]));',
    "macro format": 'println(format("{} is {}", [str_from("a"), str_from("b")]));',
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
    paths, plain, followed, whole = [], [], [], []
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
                paths.append((f"let x = {name}(1);", f"unresolved path `{name}`; {hint}"))
                paths.append((f"let x = std::{name}(1);", f"unresolved path `std::{name}`; {hint}"))
            else:
                start, of = ON[on]
                kinds = {"String": "String", "Vec": "std::vec::Vec<i64>", "array": "[i64; 2]", "Map": "std::map::Map<String, i64>", "Set": "std::set::Set<String>",
                         "Maybe": "std::result::Maybe<i64>", "Result": "std::result::Result<i64, str>", "number": "i64"}
                message = f"unknown function `{name}`" if on == "fn" else None
                plain.append((f"{start}let x = {of}{name}(1);", message, name, kinds.get(on), hint))
    for bodies in (paths[::2], paths[1::2]):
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
        ("let mut v = std::vec::new(1, 0.5); v.sort();", "type `std::vec::Vec<f64>` has no method `sort`; only `std::vec::Vec<String>` and `std::vec::Vec<i64>` have it"),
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
    expect("several names", ["a path ends in one name; write `use std::result::NAME;` for each"],
           errors("mod std;\nuse std::result::{Maybe, Result};\nfn main() { }\n").get(2))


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
        ('println("{} is {}", 1, "x")', 'println(format("{} is {}", [int_to_str(1), str_from("x")]))'),
        ('print("{}\\n", s)', 'print(format("{}\\n", [s.clone()]))'),
        ('println("{} {}", n, t)', 'println(format("{} {}", [int_to_str(n as i64), float_to_str(t as f64)]))'),
        ('println("{}", 2.5, 3)', 'println(format("{}", [float_to_str(2.5)]), 3)'),
        ('println("{}", 1 < 2)', 'println(format("{}", [str_from(if 1 < 2 { "true" } else { "false" })]))'),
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
    ("fn f(\nmut n: i64) -> i64 { n += 1; return n; } fn main() { }", "a parameter cannot be `mut`: write `let mut m = n;` in the body",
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
    ("fn main() { match 3 {\n1..=5 => println(1), _ => println(2) } }", "a pattern is one value: write `if x >= 1 && x <= 5 { ... }`",
     "fn main() { let x = 3; if x >= 1 && x <= 5 { println(1); } }"),
    ("fn main() { match 3 {\nn if n > 1 => println(1), _ => println(2) } }", "write a condition as `if ... { } else if ... { }`, and the rest as `_`",
     "fn main() { let n = 3; if n > 1 { println(1); } else if n < 0 { println(2); } match n { 1 => println(1), _ => println(2) } }"),
    ("fn main() { let mut n = 0; match 3 {\n3 => n += 1, _ => n = 5 } }", "an arm that assigns needs a block: `A => { n = 1; }`",
     "fn main() { let mut n = 0; match 3 { 3 => { n += 1; } _ => { n = 5; } } println(n); }"),
    ("fn main() { let mut n = 0;\nfor i in 0..3 invariant { n >= 0 } { n = n | i; } }", "only a `while` takes an `invariant`, and a function `requires` and `ensures`",
     "fn main() { let mut n = 0; let mut i = 0; while i < 3 invariant { n >= 0 } { n = 5; i += 1; } println(n); }"),
    ("struct P { x: i64 } fn main() { let x = 1;\nlet p = P { x }; }", "a literal gives each field a value: `P { x: x }`",
     "struct P { x: i64 } fn main() { let x = 1; let p = P { x: x }; println(p.x); }"),
    ("struct P { x: i64 } fn f(p: P) {\nlet P { x } = p; } fn main() { }", "take the fields one by one: `let x = p.x;`",
     "struct P { x: i64 } fn f(p: P) { let x = p.x; println(x); } fn main() { f(P { x: 1 }); }"),
    ("fn main() {\nlet x = loop { break; }; }", "a loop gives no value: declare a variable before it, and assign to that",
     "fn main() { let mut x = 0; loop { x = 5; break; } println(x); }"),
    ("fn main() { loop {\nbreak 5; } }", "a loop gives no value: assign it to a variable from before the loop",
     "fn main() { let mut x = 0; loop { x = 5; break; } println(x); }"),
    ("fn main() { }\nmod shapes { fn f() { } }", "a module is a file of its own: `mod shapes;` loads `shapes.kr`", None),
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
    ('fn main() { let s = str_from("s");\nprintln(format("{} {}", 1, s)); }', 'write `format("{} {}", [int_to_str(1), s.clone()])`',
     'fn main() { let s = str_from("s"); println(format("{} {}", [int_to_str(1), s.clone()])); }'),
    ('fn main() { let s = "s";\nprintln(format("{} {}", [2.5, 1.5])); }', 'write `format("{} {}", [float_to_str(2.5), float_to_str(1.5)])`',
     'fn main() { println(format("{} {}", [float_to_str(2.5), float_to_str(1.5)])); }'),
]


def syntax():
    """What is said about Rust that there is none of, and that following it helps."""
    for wrong, hint, right in SYNTAX:
        got = errors("mod std;\n" + wrong + "\n", "hint").get(3)
        expect(wrong, hint, got and got[0])
        if right:
            expect(right, {}, errors("mod std;\n" + right + "\n"))


def main():
    for check in (signatures, other_languages, closest, places, templates, syntax):
        check()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        os.chdir(tmp)
        main()
    for f in failures:
        print("FAIL (names) " + f)
    print(f"names: {checks - len(failures)} of {checks} checks passed")
    sys.exit(bool(failures))
