//! Names close to one that does not exist, for messages that say what was meant.

use crate::ast::Type;
use crate::lexer::{Tok, Token};

/// How many letters have to be added, removed, changed or swapped with their
/// neighbour to get from `a` to `b`. Case does not count.
fn distance(a: &str, b: &str) -> usize {
    let letters = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<Vec<char>>();
    let (a, b) = (letters(a), letters(b));
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let change = last[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut best = change.min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            row.push(best);
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

/// The `known` names that `name` may have been meant to be, the closest first:
/// those a few letters away, and those that it begins or that begin it.
pub fn closest<'a>(name: &str, known: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let letters = name.trim_start_matches('-').len();
    let far = (letters / 3).max(1);
    let mut found: Vec<(usize, &str)> = known
        .into_iter()
        .filter(|k| *k != name)
        .map(|k| (distance(name, k), k))
        .filter(|(d, k)| *d <= far || letters > 2 && (k.starts_with(name) || k.len() > 2 && name.starts_with(k)))
        .collect();
    found.sort();
    found.dedup();
    found.into_iter().map(|(_, k)| k).collect()
}

/// `name<T>(a: A, b: B) -> R`, without `self`.
pub fn signature(name: &str, generic: &[String], params: &[(String, Type)], ret: &Type) -> String {
    let own: Vec<String> = params.iter().filter(|(n, _)| n != "self").map(|(n, t)| format!("{}: {}", n, t)).collect();
    let generic = if generic.is_empty() { String::new() } else { format!("<{}>", generic.join(", ")) };
    let ret = if *ret == Type::Unit { String::new() } else { format!(" -> {}", ret) };
    format!("{}{}({}){}", name, generic, own.join(", "), ret)
}

/// The end of a message about `name`: the closest of the `known` names, which come
/// with their signatures. Empty when none is close.
pub fn did_you_mean(name: &str, known: &[(String, String)]) -> String {
    let near = closest(name, known.iter().map(|(n, _)| n.as_str()));
    let mut shown: Vec<String> = Vec::new();
    for n in near {
        for (_, signature) in known.iter().filter(|(k, _)| k == n) {
            let text = format!("`{}`", signature);
            if shown.len() < 3 && !shown.contains(&text) {
                shown.push(text);
            }
        }
    }
    match shown.as_slice() {
        [] => String::new(),
        [one] => format!("; did you mean {}?", one),
        [first @ .., last] => format!("; did you mean {} or {}?", first.join(", "), last),
    }
}

const BYTES: &str = "write `for i in 0..s.len() { ... s.byte(i) ... }`, which goes over the bytes";
const LOOP: &str = "write `for x in &v { ... }`, or `for i in 0..len(v) { ... v[i] ... }`";
const MATCH_MAYBE: &str = "write `match m { std::result::Maybe::Yes(x) => ..., std::result::Maybe::No => ... }`";
const MATCH_RESULT: &str = "write `match r { std::result::Result::Ok(x) => ..., std::result::Result::Err(e) => ... }`";
const MAP: &str = "write `std::map::new()`, a `Map` from `std::map`";
const SET: &str = "write `std::set::new()`, a `Set` from `std::set`";
const INPUT: &str = "write `let input = std::io::Reader::stdin();`, and `input.line()?` for the next line, which is `Maybe::No` at the end";
const READER: &str = "write `let input = std::io::Reader::open(path)?;`, and `input.line()?` for the next line, which is `Maybe::No` at the end";
const LINES: &str = "write `while let std::result::Maybe::Yes(line) = input.line()? { ... }`, which ends with the input";
const TO_INT: &str = "write `str_parse_int(s)` for a text, or `x as i64` for a number";
const TO_FLOAT: &str = "write `str_parse_float(s)` for a text, or `x as f64` for a number";
const START: &str = "write `let t = async { ... };` to start it, and `t.await` for its value";
const ALL: &str = "start each one with `async { ... }`, then `await` them one after the other";
// `std` had functions to start these up to 0.1.4.
const PYTHON: &str = "write `use python::math;` at the top of the file, or an `extern python fn`; Python starts by itself";
const NODE: &str = "write `use npm::lodash;` at the top of the file, or an `extern js fn`; Node.js starts by itself";
const GLOBAL: &str = "write `js::` before what JavaScript has without an import, as in `js::JSON.parse(text)`";
const SHARED: &str = "write `std::task::Shared::new(x)`: tasks that have a `clone` of it have the same value";
const CHANNEL: &str = "write `std::task::Channel::new(8)`, a queue with room for 8 values";
const ROUND: &str = "write `float_to_str(x, 2)` for a text with 2 decimals, or `floor(x + 0.5)`";

/// What a method `drop` that nothing calls was meant for.
pub const DROP: &str = "write `extern type File { drop: fclose }` for a handle of C, or `std::task::finally(|| { ... }, || { x.drop(); })` around the work that uses it";

/// What to write for names that Rust and other languages have: what they are used
/// on, `fn` for functions and paths, the names, and the hint. `tests/names_test.py`
/// has an example of each.
const ELSEWHERE: &[(&str, &[&str], &str)] = &[
    ("fn", &["Some"], "write `std::result::Maybe::Yes(x)`"),
    ("fn", &["None"], "write `std::result::Maybe::No`"),
    ("fn", &["Ok"], "write `std::result::Result::Ok(x)`"),
    ("fn", &["Err"], "write `std::result::Result::Err(e)`"),
    ("fn", &["String::new", "String::with_capacity"], "write `str_new()`"),
    ("fn", &["String::from"], "write `str_from(text)`"),
    ("fn", &["Vec::with_capacity", "Vec::from"], "write `std::vec::empty()` and `push` each element"),
    ("fn", &["HashMap::new", "BTreeMap::new", "HashMap::with_capacity"], MAP),
    ("fn", &["HashSet::new", "BTreeSet::new", "HashSet::with_capacity"], SET),
    ("fn", &["Box::new"], "write the value itself; an `enum` can hold itself without a box"),
    ("fn", &["env::args", "args"], "write `arg(i)`, with `i` from 1 up to `arg_count() - 1`"),
    ("fn", &["env::var", "getenv"], "write `env(name)`, which is empty for a name that is not set"),
    ("fn", &["process::exit", "exit"], "write `fn main() -> i64` and return the status from it"),
    ("fn", &["fs::read_to_string", "read_file"], "write `file_read(path)`"),
    ("fn", &["fs::write", "write_file"], "write `file_write(path, text)`"),
    ("fn", &["File::create", "BufWriter::new"], "write `file_write(path, text)`, and `file_append(path, text)` for what comes behind it"),
    ("fn", &["io::stdout", "stdout"], "write `print(text)`, which has a buffer already"),
    ("fn", &["fs::read_dir"], "write `std::fs::read_dir(path)` for the sorted entries"),
    ("fn", &["fs::create_dir_all", "create_dir_all", "makedirs", "os::makedirs"], "write `std::fs::create_dirs(path)`"),
    ("fn", &["io::stdin", "stdin"], INPUT),
    ("fn", &["File::open", "OpenOptions::new", "BufReader::new", "io::open", "fs::open", "open", "fopen", "fs::createReadStream"], READER),
    ("fn", &["input", "readline", "read_int", "gets"], "write `read_line()` for one line, or `std::io::Reader::stdin()` for all of them"),
    ("fn", &["io::read_to_string"], "write `stdin_read_all()`"),
    ("fn", &["thread::spawn"], "write `let t = spawn(|| { ... }); join(t);`"),
    ("fn", &["thread::sleep", "sleep", "asyncio::sleep", "time::sleep", "task::sleep", "setTimeout"], "write `sleep_ms(ms)`"),
    ("fn", &["import", "__import__", "importlib::import_module"], "write `use python::numpy as np;` at the top of the file"),
    ("fn", &["require"], "write `use node::fs;` or `use npm::lodash;` at the top of the file"),
    ("fn", &["py::embed_start", "py::embed_run", "py::embed_eval", "py::embed_version", "py::embed_shutdown"], PYTHON),
    ("fn", &["node::embed_start", "node::embed_run", "node::embed_version", "node::embed_stop"], NODE),
    ("fn", &["console", "JSON", "Math", "Promise", "Date", "globalThis", "BigInt", "JSON::parse", "JSON::stringify", "Promise::new"], GLOBAL),
    ("fn", &["asyncio"], "write `use python::asyncio;` for that of Python; here `async { ... }` starts a task, and `t.await` waits for it"),
    ("fn", &["async"], "write `async { ... }` for a task, or `async fn` for a function that starts one; a closure can wait as it is"),
    ("fn", &["await"], "write `x.await`, after what it waits for"),
    ("fn", &["tokio::spawn", "task::spawn", "asyncio::run", "asyncio::create_task", "runtime::block_on"], START),
    ("fn", &["asyncio::gather", "task::join", "task::join_all", "task::gather", "futures::join", "Promise::all"], ALL),
    ("fn", &["asyncio::wait_for", "time::timeout", "task::timeout"], "write `t.await_for(ms)`, which is `Maybe::No` when that is too short"),
    ("fn", &["mpsc::channel", "asyncio::Queue", "task::channel", "Queue::new"], CHANNEL),
    ("fn", &["Mutex::new", "RwLock::new", "Arc::new", "Rc::new", "RefCell::new", "Cell::new"], SHARED),
    ("fn", &["Instant::now", "SystemTime::now", "time"], "write `monotonic_ms()`"),
    ("fn", &["cmp::max"], "write `max(a, b)`"),
    ("fn", &["cmp::min"], "write `min(a, b)`"),
    ("fn", &["panic", "unreachable", "todo", "unimplemented"], "write `assert(false, \"message\")`"),
    ("fn", &["catch_unwind", "panic::catch_unwind"], "write `std::task::attempt(|| { ... })`, which is an `Err` after a run-time error"),
    ("fn", &["defer", "scopeguard::guard"], "write `std::task::finally(|| { ... }, || { cleanup })`"),
    ("fn", &["assert_eq"], "write `assert(a == b, \"message\")`"),
    ("fn", &["eprintln", "eprint"], "write `println(...)`; only an `Err` that `main` returns goes to stderr"),
    ("fn", &["to_string", "itoa"], "write `int_to_str(n)` or `float_to_str(x)`"),
    ("fn", &["int", "atoi", "parse_int", "parseInt"], TO_INT),
    ("fn", &["float", "atof", "strtod", "parse_float", "parseFloat"], TO_FLOAT),
    ("fn", &["round", "to_fixed", "toFixed"], ROUND),
    ("fn", &["hashlib::sha256", "Sha256::digest", "Sha256::new", "sha256"], "write `std::hash::sha256(text)`, or `std::hash::sha256_bytes(&bytes)` for a `Vec<u8>`"),
    ("fn", &["length", "size"], "write `len(x)`"),
    ("fn", &["substr", "substring"], "write `str_slice(s, start, end)`"),
    ("fn", &["range"], "write `for i in 0..n { ... }`"),
    ("String", &["to_uppercase", "to_ascii_uppercase", "toUpperCase"], "write `upper()`"),
    ("String", &["to_lowercase", "to_ascii_lowercase", "toLowerCase"], "write `lower()`"),
    ("String", &["as_bytes", "into_bytes"], "write `s.bytes()`, which gives a `Vec<u8>`"),
    ("String", &["chars", "char_indices"], BYTES),
    ("String", &["split_whitespace"], "write `split(\" \")` and skip the empty parts"),
    ("String", &["parse"], "write `to_int()` or `to_float()`, and `try_to_int()` or `try_to_float()` for a `Maybe`"),
    ("String", &["is_empty"], "write `s.len() == 0`"),
    ("String", &["substring", "substr"], "write `slice(start, end)`"),
    ("String", &["length", "size", "count"], "write `len()`"),
    ("String", &["to_owned", "into", "to_str"], "write `clone()`"),
    ("String", &["push", "push_str", "append"], "write `str_push(s, \"text\");`"),
    ("String", &["as_str", "borrow", "as_ref"], "a `String` can be passed as it is where a `str` is wanted"),
    ("Vec", &["iter", "iter_mut", "into_iter"], LOOP),
    ("array", &["iter", "iter_mut", "into_iter"], LOOP),
    ("array", &["push", "append", "pop", "insert", "remove"], "an array keeps its length; use a `Vec`, from `std::vec::empty()`"),
    ("array", &["join"], "a `Vec<String>` has `join`: `push` the texts to one, from `std::vec::empty()`; or write `format(\"{} {}\", [a, b])`"),
    ("Vec", &["append", "add", "push_back"], "write `push(x)`, or `extend(&other)` for the elements of another `Vec`"),
    ("Vec", &["length", "size", "count"], "write `len()`"),
    ("Vec", &["includes", "has"], "write `contains(x)`"),
    ("Vec", &["findIndex", "find_index"], "write `position(|x: &T| -> bool { ... })`, which is `Maybe::No` when there is none"),
    ("Vec", &["sorted", "sort_unstable"], "write `sort()`, or `sort_by_key(|x: &T| -> i64 { ... })`"),
    ("Vec", &["forEach", "for_each"], "write `for x in &v { ... }`"),
    ("Vec", &["reduce"], "write `fold(start, |sum: A, x: &T| -> A { ... })`"),
    ("Vec", &["delete", "erase", "swap_remove"], "write `remove(i)`"),
    ("Vec", &["with_capacity"], "write `std::vec::empty()`"),
    ("Map", &["contains_key", "containsKey", "has_key", "has"], "write `contains(key)`"),
    ("Map", &["get_or_default", "getOrDefault"], "write `get_or(key, other)`"),
    ("Map", &["entry", "get_mut"], "write `m.insert(key, m.get_or(key, 0) + 1);`"),
    ("Map", &["put", "set", "add"], "write `insert(key, value)`"),
    ("Map", &["iter", "items", "entries"], "write `for i in 0..m.len() { ... m.key_at(i) ... m.value_at(i) ... }`"),
    ("Map", &["delete", "erase"], "write `remove(key)`"),
    ("Map", &["length", "size", "count"], "write `len()`"),
    ("Set", &["add", "put"], "write `insert(key)`"),
    ("Set", &["has"], "write `contains(key)`"),
    ("Set", &["iter"], "write `for i in 0..s.len() { ... s.key_at(i) ... }`"),
    ("Set", &["delete", "erase", "discard"], "write `remove(key)`"),
    ("Set", &["length", "size", "count"], "write `len()`"),
    ("Maybe", &["is_some"], "write `is_yes()`"),
    ("Maybe", &["is_none"], "write `is_no()`"),
    ("Maybe", &["expect"], "write `unwrap()`"),
    ("Maybe", &["unwrap_or_default", "get_or", "or"], "write `unwrap_or(value)`"),
    ("Maybe", &["and_then", "filter", "or_else", "unwrap_or_else"], MATCH_MAYBE),
    ("Result", &["expect"], "write `unwrap()`"),
    ("Result", &["unwrap_or_default"], "write `unwrap_or(value)`"),
    ("Result", &["and_then", "or_else", "unwrap_or_else", "unwrap_err"], MATCH_RESULT),
    ("Channel", &["recv", "try_recv", "get", "pop", "shift", "next"], "write `receive()`, which is `Maybe::No` when the channel is closed"),
    ("Channel", &["put", "push", "try_send"], "write `send(x)`"),
    ("Reader", &["lines", "readlines", "iter", "next", "next_line", "read_line", "readline", "readLine", "eof", "is_eof", "at_end", "has_next"], LINES),
    ("Reader", &["read", "read_exact", "read_bytes", "chunks"], "write `input.chunk(65536)?` for the next bytes, which is `Maybe::No` at the end"),
    ("Reader", &["read_to_string", "read_to_end", "read_all"], "write `file_read(path)` or `stdin_read_all()`, which have all of it in memory"),
    ("Reader", &["close"], "leave it out: the file is closed with its last `Reader`"),
    ("Task", &["join", "result", "wait", "get", "then"], "write `t.await`"),
    ("Task", &["done", "is_finished"], "write `is_done()`"),
    ("number", &["to_string"], "write `int_to_str(n)`, or `float_to_str(x)` for a float"),
    ("number", &["round", "to_fixed", "toFixed"], ROUND),
    ("number", &["powi", "powf"], "write `pow(x, y)`"),
    ("number", &["wrapping_mul", "wrapping_add"], "a result that does not fit is an error; keep it small with a mask, as in `(h * 31) & 0xFFFFFFFF`"),
    ("use", &["collections::HashMap", "collections::BTreeMap"], "write `use std::map::Map;`"),
    ("use", &["collections::HashSet", "collections::BTreeSet"], "write `use std::set::Set;`"),
    ("use", &["fs::File", "fs::OpenOptions", "io::BufReader", "io::BufRead", "io::Read", "io::stdin"], "write `use std::io::Reader;`"),
    ("use", &["io::Write", "io::BufWriter", "io::stdout"], "leave it out: `print` has a buffer already, and `file_append(path, text)` writes to a file"),
    ("use", &["sync::mpsc", "mpsc::channel", "mpsc::Sender"], "write `use std::task::Channel;`"),
    ("use", &["sync::Mutex", "sync::Arc", "rc::Rc", "cell::RefCell", "cell::Cell"], "write `use std::task::Shared;`"),
    ("macro", &["println", "print", "eprintln"], "write `println(a, b)` without the `!`, or `println(format(\"{} is {}\", [a, b]))` for `String`s in a text"),
    ("macro", &["format"], "write `format(\"{} is {}\", [a, b])` without the `!`, where `a` and `b` are `String`s"),
    ("macro", &["vec"], "write `std::vec::empty()` and `push` each element, or an array `[1, 2, 3]`"),
    ("macro", &["assert", "debug_assert"], "write `assert(ok, \"message\")` without the `!`"),
    ("macro", &["assert_eq"], "write `assert(a == b, \"message\")`"),
    ("macro", &["panic", "unreachable", "todo", "unimplemented"], "write `assert(false, \"message\")`"),
];

/// The hint for a `name` that other languages have, used `on` a type or as a function.
pub fn elsewhere(on: &str, name: &str) -> Option<String> {
    let mut segments = name.rsplitn(3, "::");
    let (last, of) = (segments.next().unwrap_or(name), segments.next());
    if let (Some(of), "MAX" | "MIN") = (of, last) {
        let (low, high) = crate::check::int_type_range(&integer(of)?)?;
        return Some(format!("write `{}`", if last == "MAX" { high } else { low }));
    }
    // `std::collections::HashMap::new` is as good as `HashMap::new`.
    let end = of.map_or(last.to_string(), |of| format!("{}::{}", of, last));
    let known = |(o, names, _): &&(&str, &[&str], &str)| *o == on && names.contains(&end.as_str());
    ELSEWHERE.iter().find(known).map(|(_, _, hint)| hint.to_string())
}

/// What to write for syntax of Rust that there is none of. The parser stopped at the
/// token `at` with `msg`. `tests/names_test.py` has an example of each.
pub fn syntax(toks: &[Token], at: usize, msg: &str) -> Option<&'static str> {
    let tok = |back: usize| at.checked_sub(back).and_then(|i| toks.get(i)).map_or(&Tok::Eof, |t| &t.tok);
    let word = |back: usize| if let Tok::Ident(s) = tok(back) { s.as_str() } else { "" };
    // The bracket that is open at `at`, and what is before it.
    let open = || {
        let mut depth = 0;
        for i in (0..at).rev() {
            match toks[i].tok {
                Tok::RParen | Tok::RBracket | Tok::RBrace => depth += 1,
                Tok::LParen | Tok::LBracket | Tok::LBrace if depth > 0 => depth -= 1,
                Tok::LParen | Tok::LBracket | Tok::LBrace => return (&toks[i].tok, i.checked_sub(1).map(|i| &toks[i].tok)),
                _ => {}
            }
        }
        (&Tok::Eof, None)
    };
    let wants = |what: &str| msg.starts_with("expected") && msg[8..].trim_start().starts_with(what);
    let first = at == 0 || toks[at - 1].span.line < toks[at].span.line;
    Some(match tok(0) {
        Tok::Ident(w) if (w == "import" || w == "from") && first => {
            "write `use python::numpy as np;` for a module of Python, and `use node::fs;` or `use npm::lodash;` for one of JavaScript"
        }
        Tok::Str(_) if *tok(1) == Tok::Extern => "leave out the name of the ABI: `extern fn f(x: i64) -> i64;` is a function of C",
        Tok::Ident(w) if *tok(1) == Tok::Extern && matches!(w.as_str(), "javascript" | "JavaScript" | "node" | "typescript" | "ts") => "write `extern js fn`",
        Tok::Ident(w) if *tok(1) == Tok::Extern && matches!(w.as_str(), "py" | "Python" | "python3") => "write `extern python fn`",
        Tok::Ident(_) if *tok(1) == Tok::Extern => "code in a program can be `extern python`, `extern js` or `extern rust`",
        Tok::Ident(w) if wants("`fn`") && matches!(w.as_str(), "def" | "function") => "write `fn`, as for a function of Krait: only what is between its braces is of the other language",
        _ if word(1) == "await" => "write `x.await`, after what it waits for",
        Tok::Colon | Tok::Pipe if *tok(2) == Tok::Pipe && word(3) == "async" => "a closure is not `async`, and can wait as it is: `|x: i64| -> i64 { sleep_ms(x); x }`",
        _ if word(1) == "new" => "write `X.new(...)`, as in `js::Date.new(0)`",
        Tok::Eq if *tok(1) == Tok::EqEq => "write `==`, which is `===` for objects of JavaScript",
        Tok::Colon if wants("`]`") => "write `x[python::slice(1, 2)]` for an object of Python, and `x.slice(1, 2)` for a text or a `Vec`",
        Tok::Ident(w) if w == "is" => "write `==`; `None` of Python is `()`",
        Tok::Comma if *tok(2) == Tok::For => "a loop has one variable: write `for i in 0..len(v) { let x = v[i]; ... }`, or `for pair in d.items() { ... pair[0] ... }`",
        Tok::Ident(w) if w == "pub" || word(1) == "pub" => "leave out `pub`: other files can use everything",
        Tok::Ident(w) if w == "static" && wants("`fn`") => "write `const`",
        Tok::Ident(w) if w == "type" && wants("`fn`") => "there are no type aliases: write the type itself",
        Tok::Mut => match open() {
            (_, Some(Tok::Let | Tok::Mut)) => "write `let mut (a, b) = ...`",
            _ => "a parameter cannot be `mut`: write `let mut m = n;` in the body",
        },
        Tok::LParen if *tok(1) == Tok::For => "a loop has one variable: write `for i in 0..len(v) { let x = v[i]; ... }`",
        Tok::DotDot | Tok::DotDotEq if wants("`=>`") => "a pattern is one value: write `if x >= 1 && x <= 5 { ... }`",
        Tok::DotDot | Tok::DotDotEq => match open() {
            (Tok::LBracket, _) => "an index is one number: write `s.slice(from, to)` for a part of `s`",
            (Tok::LParen, _) => "a range only follows `in`: to count down, write `while i > 0 { i -= 1; ... }`",
            _ => return None,
        },
        Tok::LBrace if wants("`=`") => "take the fields one by one: `let x = p.x;`",
        Tok::LBrace if word(1) == "loop" => "a loop gives no value: declare a variable before it, and assign to that",
        Tok::LBrace if *tok(2) == Tok::Mod => "a module is a file of its own: `mod shapes;` loads `shapes.kr`",
        Tok::LBrace if word(1).starts_with(char::is_uppercase) => "a literal gives each field a value: `P { x: x }`",
        Tok::Eq | Tok::PlusEq | Tok::MinusEq | Tok::StarEq | Tok::SlashEq if wants("`,`") => "an arm that assigns needs a block: `A => { n = 1; }`",
        Tok::Ident(w) if w == "invariant" && wants("`{`") => "only a `while` takes an `invariant`, and a function `requires` and `ensures`",
        Tok::Fn if wants("expression") => "a function cannot be inside another: move it out, or write a closure",
        Tok::RBracket if wants("`;`") => "there are no slices: take `&Vec<i64>`, or `&[i64; 3]` for an array",
        Tok::Colon if wants("`>`") => "leave out the bound: an `impl` has none",
        _ if msg.starts_with("a pattern must be") => "write a condition as `if ... { } else if ... { }`, and the rest as `_`",
        _ if wants("`{`") && word(1) == "where" => "write the bound with the name: `fn f<T: Show>(x: T)`",
        _ if wants("`{`") && *tok(1) == Tok::Pipe => "a closure has a block, and the type of its value: `|x: i64| -> i64 { x + 1 }`",
        _ if wants("`;`") && *tok(1) == Tok::Break => "a loop gives no value: assign it to a variable from before the loop",
        _ => return None,
    })
}

/// What to write for a type of another language.
pub fn other_type(name: &str) -> &'static str {
    match name {
        "Option" => "; use `Maybe` from `std::result`",
        "HashMap" | "BTreeMap" => "; use `Map` from `std::map`",
        "HashSet" | "BTreeSet" => "; use `Set` from `std::set`",
        "Box" => "; leave out the box: an `enum` can hold itself",
        "char" => "; use `u8` for a byte, or a `String`",
        "int" | "isize" | "usize" => "; use `i64`",
        "float" | "double" => "; use `f64`",
        "string" => "; use `String`, or `str` for a borrowed one",
        "Self" => "; write the name of the type",
        "PyObject" | "PyAny" => "; use `Py`",
        "JsValue" | "any" => "; use `Js`",
        "Promise" | "JoinHandle" | "Future" | "Coroutine" | "Awaitable" => "; use `Task` from `std::task`",
        "Mutex" | "RwLock" | "Arc" | "Rc" | "RefCell" | "Cell" => "; use `Shared` from `std::task`",
        "Sender" | "Receiver" | "Queue" => "; use `Channel` from `std::task`",
        _ => "",
    }
}

fn integer(name: &str) -> Option<Type> {
    use Type::*;
    [I8, I16, I32, I64, U8, U16, U32, U64].into_iter().find(|t| t.to_string() == name)
}
