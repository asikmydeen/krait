//! What a program may do when it runs: where it can stop with an error, and
//! what it does outside its own memory.
//!
//! This reads the generated C instead of repeating the compiler's rules: a check
//! that code generation left in is a place that can stop, whatever the reason it
//! was left in. When something is not understood, it is reported.

use crate::ast::{site_of, sites, Foreign, Item, Program, Source, Span, StructDecl};
use crate::check::{ContractReport, ContractStatus};
use crate::codegen_c::{c_name, mangle};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The effects `--allow-effects` can name.
pub const EFFECTS: [&str; 12] = ["print", "input", "files", "network", "env", "process", "threads", "time", "extern", "python", "javascript", "window"];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Trap {
    pub span: Span,
    /// The kind the runtime error has: "bounds", "overflow", "stack", ...
    pub kind: String,
    pub fn_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Effect {
    pub effect: &'static str,
    pub fn_name: String,
    /// The function outside Saanru that has the effect.
    pub through: String,
    pub span: Span,
}

pub struct Audit {
    pub traps: Vec<Trap>,
    pub effects: Vec<Effect>,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Id(String),
    Str(String),
    Num(usize),
    P(char),
}

#[derive(Default)]
struct Node {
    /// Kinds of errors raised here, with the place when the code names one.
    fails: Vec<(String, Option<(String, usize)>)>,
    /// Calls of other nodes, with the place they pass on.
    calls: Vec<(String, Option<(String, usize)>)>,
    /// Nodes whose address is taken.
    taken: Vec<String>,
    indirect: bool,
    /// Called names that the generated code does not define.
    outside: BTreeSet<String>,
}

fn tokens(c: &str) -> Vec<Tok> {
    let b: Vec<char> = crate::codegen_c::without_runtimes(c).chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    while i < b.len() {
        let ch = b[i];
        if ch == '\n' {
            line_start = true;
            i += 1;
        } else if ch.is_whitespace() {
            i += 1;
        } else if ch == '#' && line_start {
            while i < b.len() && b[i] != '\n' {
                i += if b[i] == '\\' { 2 } else { 1 };
            }
        } else if ch == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && b.get(i + 1) == Some(&'*') {
            i += 2;
            while i < b.len() && !(b[i] == '*' && b.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i += 2;
        } else if ch == '"' || ch == '\'' {
            line_start = false;
            let mut text = String::new();
            i += 1;
            while i < b.len() && b[i] != ch {
                if b[i] == '\\' {
                    i += 1;
                }
                text.extend(b.get(i));
                i += 1;
            }
            i += 1;
            out.push(if ch == '"' { Tok::Str(text) } else { Tok::P('\'') });
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            line_start = false;
            let from = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            out.push(Tok::Id(b[from..i].iter().collect()));
        } else if ch.is_ascii_digit() {
            line_start = false;
            let from = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '.') {
                i += 1;
            }
            out.push(Tok::Num(b[from..i].iter().collect::<String>().parse().unwrap_or(0)));
        } else {
            line_start = false;
            out.push(Tok::P(ch));
            i += 1;
        }
    }
    out
}

/// The index of the bracket that closes the one at `open`.
fn closing(t: &[Tok], open: usize) -> usize {
    let mut depth = 0;
    for (i, tok) in t.iter().enumerate().skip(open) {
        match tok {
            Tok::P('(') | Tok::P('{') => depth += 1,
            Tok::P(')') | Tok::P('}') => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    t.len() - 1
}

/// Function name and body range of every definition.
fn definitions(t: &[Tok]) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut params: Option<usize> = None;
    while i < t.len() {
        match &t[i] {
            Tok::P('(') => {
                params = Some(i);
                i = closing(t, i);
            }
            Tok::P('{') => {
                let end = closing(t, i);
                if let (Some(open), Some(Tok::P(')'))) = (params, i.checked_sub(1).map(|p| &t[p])) {
                    if let Some(Tok::Id(name)) = open.checked_sub(1).map(|p| &t[p]) {
                        out.push((name.clone(), i, end));
                    }
                }
                i = end;
                params = None;
            }
            Tok::P(';') => params = None,
            _ => {}
        }
        i += 1;
    }
    out
}

/// The effect of a C function; `None` when it has none.
pub fn effect_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "printf" | "putchar" | "putc" | "fprintf" | "stdout" => "print",
        "getline" | "getc" | "stdin" => "input",
        "fopen" | "open" | "opendir" | "remove" | "mkdir" | "stat" => "files",
        "getenv" => "env",
        "popen" | "system" => "process",
        "pthread_create" => "threads",
        "clock_gettime" | "gettimeofday" | "usleep" | "getpid" => "time",
        // `exit` is how a helper reports that memory ran out.
        // On what one of the above opened, or on nothing but memory.
        "close" | "isatty" | "fclose" | "fread" | "fwrite" | "fwrite_unlocked" | "fputs" | "fflush" | "ferror" | "pread" | "memchr" | "fileno" | "fstat" | "setvbuf" | "closedir" | "readdir" | "pclose" | "pthread_join" | "pthread_detach" | "pthread_self" | "pthread_equal"
        | "pthread_attr_init" | "pthread_attr_setstacksize" | "pthread_attr_destroy" | "pthread_mutex_init" | "pthread_mutex_destroy" | "pthread_mutex_lock" | "pthread_mutex_unlock" | "malloc" | "posix_memalign" | "madvise" | "sysconf"
        | "calloc" | "realloc" | "free" | "memcmp" | "memcpy" | "memmove" | "memset" | "snprintf" | "strcmp" | "strdup" | "strerror"
        | "strlen" | "strtoll" | "strtod" | "fmod" | "sqrt" | "floor" | "sin" | "cos" | "pow" | "fabs" | "isnan" | "isfinite" | "isnormal" | "signbit"
        | "S_ISDIR" | "S_ISREG" | "WIFEXITED" | "WEXITSTATUS" | "INT64_C" | "UINT64_C" | "sizeof" | "if" | "while" | "for" | "switch" | "return" | "case"
        // The words of C in front of a `(`.
        | "void" | "__typeof__"
        | "defined" | "exit" | "_exit" | "_setjmp" | "_longjmp" | "raise" | "signal" => return None,
        n if n.starts_with("saanru_rust_") => "extern",
        "saanru_input_stdin" | "saanru_read_line" | "saanru_stdin_read_all" => "input",
        "saanru_input_open" | "saanru_list_dir" | "saanru_dir_entries" => "files",
        n if n.starts_with("saanru_input_") => return None,
        // Where the program itself is, which stays the same.
        "saanru_app_folder" | "saanru_app_is_told" | "saanru_app_is_bundled" => return None,
        // Only a window asks it, whether what the program was started with is there.
        "saanru_app_place" => "window",
        "saanru_disk_is_mac" => return None,
        "saanru_follow_why" | "saanru_follow_rest" | "saanru_follow_end" => return None,
        n if n.starts_with("saanru_disk_") || n.starts_with("saanru_follow_") || n.starts_with("saanru_store_") => "files",
        n if n.starts_with("saanru_ui_") => return None,
        n if n.starts_with("saanru_win_") || n.starts_with("saanru_page_") => "window",
        "saanru_task_sleep" | "saanru_task_join_for" => "time",
        "saanru_task_errand" => "threads",
        n if n.starts_with("saanru_py_") => "python",
        n if n.starts_with("saanru_js_") => "javascript",
        n if n.starts_with("saanru_task_") || n.starts_with("saanru_port_") || n == "saanru_ports_rung" => return None,
        // Of `net.c`, what is about no connection. All that is not listed counts as one.
        "saanru_net_file_open" | "saanru_net_folder" => "files",
        "saanru_net_fork" | "saanru_net_kill" | "saanru_net_ended" | "saanru_net_quit" | "saanru_net_lifeline" | "saanru_net_let_go" | "saanru_net_signals" | "saanru_net_signals_end" => "process",
        "saanru_net_date" | "saanru_net_date_line" => "time",
        "saanru_net_append" | "saanru_net_can_fork" | "saanru_net_clear" | "saanru_net_copy" | "saanru_net_cores" | "saanru_net_count" | "saanru_net_crowd_new" | "saanru_net_crowd_share"
        | "saanru_net_crowd_free" | "saanru_net_date_read" | "saanru_net_deals" | "saanru_net_decoded" | "saanru_net_decoded_text" | "saanru_net_encoded"
        | "saanru_net_failed" | "saanru_net_file_changed" | "saanru_net_file_free" | "saanru_net_file_mark" | "saanru_net_file_missing" | "saanru_net_file_share" | "saanru_net_file_size"
        | "saanru_net_files" | "saanru_net_free" | "saanru_net_function_free" | "saanru_net_function_get" | "saanru_net_function_new" | "saanru_net_function_share"
        | "saanru_net_is_utf8" | "saanru_net_is_utf8_text" | "saanru_net_log" | "saanru_net_move" | "saanru_net_room" | "saanru_net_share" | "saanru_net_text"
        | "saanru_net_unmask" | "saanru_net_view" | "saanru_net_went_well" | "saanru_net_why" | "saanru_net_ws_accept" | "saanru_net_ws_code"
        | "saanru_net_ws_head" | "saanru_net_ws_key" | "saanru_net_ws_masked" | "saanru_tls_context_free" | "saanru_tls_context_share" | "saanru_tls_missing" | "saanru_tls_dials" => return None,
        n if n.starts_with("saanru_net_") || n.starts_with("saanru_tls_") => "network",
        n if n.starts_with("__builtin_") || n.starts_with("__atomic_") || n.starts_with("SAANRU_") || n == "__attribute__" => return None,
        _ => "extern",
    })
}

/// The effect that a function of the runtime has besides that of `effect_of`.
fn effect_too(name: &str) -> Option<&'static str> {
    // They read the certificates and keys that the program names.
    matches!(name, "saanru_tls_server" | "saanru_tls_trust").then_some("files")
}

/// The errors that a function of the runtime can end the program with, which are not in
/// `c` any more.
fn fails_as(symbol: &str) -> &'static [&'static str] {
    match symbol {
        // A stack for the task can be too much for the system.
        "saanru_task_start" | "saanru_task_attempt" => &["unsupported"],
        "saanru_task_join" | "saanru_task_join_for" => &["deadlock"],
        "saanru_task_line_wait" | "saanru_port_get" | "saanru_port_put" => &["deadlock"],
        "saanru_task_check" => &["task"],
        // C gets the port, and may send what is not of its type.
        "saanru_port_of" => &["type"],
        "saanru_read_line" | "saanru_stdin_read_all" => &["unsupported"],
        // Two tasks that wait for the same thing at one connection.
        "saanru_net_accept" | "saanru_net_crowd_accept" | "saanru_net_crowd_idle" | "saanru_net_read" | "saanru_net_take" | "saanru_net_write" | "saanru_net_send_file"
        | "saanru_tls_start" | "saanru_net_ws_key" | "saanru_net_ws_masked" | "saanru_net_page_ask" | "saanru_net_page_read" | "saanru_net_page_open" | "saanru_net_page_message" => &["unsupported"],
        // `saanru_rust_0_name`, not what the runtime has.
        s if s.strip_prefix("saanru_rust_").is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit())) => &["rust"],
        _ => &[],
    }
}

fn read_node(t: &[Tok], from: usize, to: usize, defined: &HashMap<String, usize>, externs: &HashMap<String, String>, node: &mut Node) {
    let mut i = from;
    // Where the last operation of another language is, which its description says.
    let mut operation = None;
    while i < to {
        let Tok::Id(name) = &t[i] else {
            // `(*f)(...)` calls whatever `f` holds.
            if matches!(t[i], Tok::P(')')) && t[i + 1] == Tok::P('(') {
                let mut open = i;
                let mut depth = 0;
                while open > from {
                    match t[open] {
                        Tok::P(')') => depth += 1,
                        Tok::P('(') => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                    open -= 1;
                }
                let holds_member = t[open..i].windows(2).any(|w| w[0] == Tok::P('.') && w[1] == Tok::Id("f".to_string()));
                if t[open + 1] == Tok::P('*') && t[open + 2..i].iter().all(|x| matches!(x, Tok::Id(_))) && i - open == 3 || holds_member {
                    node.indirect = true;
                }
            }
            i += 1;
            continue;
        };
        let called = t[i + 1] == Tok::P('(');
        let member = i > 0 && (t[i - 1] == Tok::P('.') || (t[i - 1] == Tok::P('>') && t[i - 2] == Tok::P('-')));
        if let Some(symbol) = externs.get(name) {
            // Called, or handed to something that may.
            node.outside.insert(name.clone());
            node.fails.extend(fails_as(symbol).iter().map(|kind| (kind.to_string(), None)));
        } else if name.ends_with("_site") && matches!(&t[i + 1..i + 4], [Tok::Id(_), Tok::P('='), Tok::P('{')]) {
            operation = t[i + 4..to].windows(3).find_map(|w| match w {
                [Tok::Str(f), Tok::P(','), Tok::Num(code)] => Some((f.clone(), *code)),
                _ => None,
            });
        } else if member {
            node.indirect |= called;
        } else if let (true, true, Tok::Id(drop)) = (called, name == "SAANRU_OWNER", &t[i + 2]) {
            // An error that is caught calls it on the way.
            node.calls.push((drop.clone(), None));
            i += 3;
        } else if called {
            let end = closing(t, i + 1);
            let place = match (&t[end - 3], &t[end - 1]) {
                (Tok::Str(f), Tok::Num(code)) if t[end - 2] == Tok::P(',') => Some((f.clone(), *code)),
                // Here the message comes between the two.
                (_, Tok::Num(code)) if name == "saanru_assert_fail" => match &t[i + 2] {
                    Tok::Str(f) => Some((f.clone(), *code)),
                    _ => None,
                },
                _ => None,
            };
            if name == "saanru_fail" || name == "saanru_fail_with" {
                let kind = match &t[i + 2] {
                    Tok::Str(k) => k.clone(),
                    _ => "error".to_string(),
                };
                // Its arguments are the kind, function, message and place.
                let place = match (&t[i + 4], &t[end - 1]) {
                    (Tok::Str(f), Tok::Num(code)) if *code > 0 => Some((f.clone(), *code)),
                    _ => None,
                };
                node.fails.push((kind, place));
            } else if t[end - 1] == Tok::Id("stderr".to_string()) || t[i + 2] == Tok::Id("stderr".to_string()) {
                // The message of an error, which is not the program's output.
            } else if !defined.contains_key(name) {
                // Without a place for what went wrong, that ends the program.
                if let (true, Some("python" | "javascript")) = (t[end - 1] == Tok::Id("NULL".to_string()), effect_of(name)) {
                    node.fails.extend(effect_of(name).map(|kind| (kind.to_string(), operation.take())));
                }
                node.fails.extend(fails_as(name).iter().map(|kind| (kind.to_string(), place.clone())));
                node.outside.insert(name.clone());
            } else {
                node.calls.push((name.clone(), place));
            }
        } else if matches!(name.as_str(), "stdin" | "stdout") {
            // Whoever gets one reads what the user gives the program, or prints.
            node.outside.insert(name.clone());
        } else if defined.contains_key(name) {
            node.taken.push(name.clone());
        }
        i += 1;
    }
}

/// Which C functions a function of the program may run.
pub struct Graph {
    ids: HashMap<String, usize>,
    names: Vec<String>,
    next: Vec<BTreeSet<usize>>,
}

impl Graph {
    pub fn new(c: &str) -> Graph {
        let (ids, names, nodes) = read_nodes(&tokens(c), &HashMap::new());
        let all: BTreeSet<usize> = (0..names.len()).collect();
        let next = edges(&ids, &names, &nodes, &all);
        Graph { ids, names, next }
    }

    /// Whether running the C function `from` may run `to`.
    pub fn may_run(&self, from: &str, to: &str) -> bool {
        self.ids.get(from).is_none_or(|n| reach(&self.next, *n).iter().any(|n| self.names[*n] == to))
    }
}

fn read_nodes(t: &[Tok], externs: &HashMap<String, String>) -> (HashMap<String, usize>, Vec<String>, Vec<Node>) {
    let defs = definitions(t);
    let mut ids: HashMap<String, usize> = HashMap::new();
    let mut names = Vec::new();
    for (name, _, _) in &defs {
        ids.entry(name.clone()).or_insert_with(|| {
            names.push(name.clone());
            names.len() - 1
        });
    }
    let mut nodes: Vec<Node> = names.iter().map(|_| Node::default()).collect();
    for (name, from, to) in &defs {
        read_node(t, *from, *to, &ids, externs, &mut nodes[ids[name]]);
    }
    // A function that Python calls cannot wait where Node.js has the thread.
    let has = |table: &str| t.iter().any(|x| matches!(x, Tok::Id(n) if n == table));
    if has("saanru_py_guests") && has("saanru_js_guests") {
        let waits = [
            "saanru_task_join", "saanru_task_join_for", "saanru_task_line_wait", "saanru_task_pause", "saanru_task_sleep", "saanru_task_errand", "saanru_py_await", "saanru_js_await", "saanru_js_run",
            "saanru_input_line", "saanru_input_chunk", "saanru_read_line", "saanru_stdin_read_all",
        ];
        for n in &mut nodes {
            if n.outside.iter().any(|name| waits.contains(&externs.get(name).unwrap_or(name).as_str())) {
                n.fails.extend([("unsupported".to_string(), None)]);
            }
        }
    }
    (ids, names, nodes)
}

/// What each node may run next. A call through a value may reach every function
/// whose address something in `live` takes.
fn edges(ids: &HashMap<String, usize>, names: &[String], nodes: &[Node], live: &BTreeSet<usize>) -> Vec<BTreeSet<usize>> {
    let taken: BTreeSet<usize> = live.iter().filter(|n| is_written(&names[**n])).flat_map(|n| &nodes[*n].taken).map(|n| ids[n]).collect();
    nodes
        .iter()
        .map(|n| {
            let mut to: BTreeSet<usize> = n.calls.iter().map(|(c, _)| c).chain(&n.taken).map(|c| ids[c]).collect();
            if n.indirect {
                to.extend(&taken);
            }
            to
        })
        .collect()
}

/// Everything that running `from` may run.
fn reach(next: &[BTreeSet<usize>], from: usize) -> BTreeSet<usize> {
    let mut seen = BTreeSet::new();
    let mut todo: Vec<usize> = next[from].iter().copied().collect();
    while let Some(n) = todo.pop() {
        if seen.insert(n) {
            todo.extend(&next[n]);
        }
    }
    seen
}

/// Whether the C function comes from a function or closure in the source.
fn is_written(name: &str) -> bool {
    name.starts_with("saanru_f_") || name.starts_with("saanru_clo_")
}

/// Function pointer targets grow as each newly reachable body is inspected.
fn reachable(ids: &HashMap<String, usize>, names: &[String], nodes: &[Node], roots: &[String])
    -> (BTreeSet<usize>, Vec<BTreeSet<usize>>)
{
    let mut live: BTreeSet<_> = roots.iter().filter_map(|r| ids.get(r)).copied().collect();
    // Rust calls these with what a function of Saanru has given it.
    live.extend(ids.iter().filter(|(n, _)| n.starts_with(crate::glue::RESULT_END)).map(|(_, id)| *id));
    loop {
        let next = edges(ids, names, nodes, &live);
        let before = live.len();
        let mut todo: Vec<_> = live.iter().copied().collect();
        while let Some(n) = todo.pop() {
            for &callee in &next[n] {
                if live.insert(callee) { todo.push(callee); }
            }
        }
        if live.len() == before {
            return (live, next);
        }
    }
}

/// Extern symbols a native executable, test driver or library export can use.
/// Merely loading the bundled `std` declares both runtimes.
pub fn native_imports(program: &Program, c: &str, roots: &[String]) -> BTreeSet<String> {
    let mut symbols = HashMap::new();
    for item in &program.items {
        match item {
            Item::Fn(f) => {
                if let Some(symbol) = &f.c_symbol {
                    let name = if f.is_rust() { symbol.clone() } else { crate::codegen_c::extern_name(&f.name) };
                    symbols.insert(name, symbol.clone());
                }
            }
            Item::Struct(StructDecl { opaque: Some(o), .. }) => {
                for symbol in std::iter::once(&o.drop).chain(&o.clone) {
                    symbols.insert(crate::codegen_c::keeper_name(symbol), symbol.clone());
                }
            }
            _ => {}
        }
    }
    let (ids, names, nodes) = read_nodes(&tokens(c), &symbols);
    let (live, _) = reachable(&ids, &names, &nodes, roots);
    live.iter().flat_map(|n| &nodes[*n].outside).filter_map(|s| symbols.get(s).cloned()).collect()
}

/// `c` is the C generated for `program`, with every check that was not proved
/// unnecessary; `reports` says which contracts were proved.
pub fn audit(program: &Program, reports: &[ContractReport], c: &str) -> Audit {
    audit_from(program, reports, c, None)
}

pub fn audit_from(program: &Program, reports: &[ContractReport], c: &str, only_roots: Option<&BTreeSet<String>>) -> Audit {
    // The functions declared with `extern fn`: the name in `c`, and that of the symbol.
    let mut externs: HashMap<String, String> = HashMap::new();
    // What `extern rust fn` imports, by the name of its symbol.
    let mut imports: HashMap<&str, String> = HashMap::new();
    // C name -> (Saanru name, declaration).
    let mut known: HashMap<String, (String, Span)> = HashMap::new();
    let mut roots = Vec::new();
    let std = crate::loader::std_files();
    // Clauses of `requires`, by C name and by place.
    let mut requires: HashMap<String, usize> = HashMap::new();
    let mut required: BTreeSet<Span> = BTreeSet::new();
    for item in &program.items {
        match item {
            Item::Fn(f) if f.is_extern => {
                let source = f.c_symbol.clone().unwrap_or(f.name.clone());
                externs.insert(crate::codegen_c::extern_name(&f.name), source);
            }
            Item::Fn(f) => {
                if let (Some(symbol), Some(Foreign { source: Source::Path(path), .. })) = (&f.c_symbol, &f.foreign) {
                    imports.insert(symbol, path.concat());
                }
                known.insert(c_name(&f.name), (f.name.clone(), f.span));
                if !f.requires.is_empty() {
                    requires.insert(c_name(&f.name), f.requires.len());
                    required.extend(f.requires.iter().map(|e| e.span));
                }
                if only_roots.map_or_else(|| !std.get(f.span.file as usize).copied().unwrap_or(false), |r| r.contains(&f.name)) {
                    roots.push(c_name(&f.name));
                }
            }
            Item::Struct(s) => {
                known.insert(format!("saanru_drop_{}", mangle(&s.name)), (format!("freeing `{}`", s.name), s.span));
            }
            Item::Enum(e) => {
                known.insert(format!("saanru_drop_{}", mangle(&e.name)), (format!("freeing `{}`", e.name), e.span));
            }
            _ => {}
        }
    }
    let (ids, names, nodes) = read_nodes(&tokens(c), &externs);

    // A call through a value may reach every function whose address the running
    // part of the program takes, which in turn decides what runs.
    let (live, next) = if only_roots.is_some() {
        // A caller in another package can supply a function, closure or trait object. Its
        // address is taken in that caller, outside the audited roots. Only an indirect call
        // can add these targets; direct-only functions keep their own reachable subgraph.
        let all = (0..nodes.len()).collect();
        let next = edges(&ids, &names, &nodes, &all);
        let mut live = BTreeSet::new();
        let mut todo: Vec<_> = roots.iter().filter_map(|name| ids.get(name)).copied().collect();
        // Rust invokes the generated release functions for owning values it receives.
        todo.extend(ids.iter().filter(|(n, _)| n.starts_with(crate::glue::RESULT_END)).map(|(_, id)| *id));
        while let Some(n) = todo.pop() {
            if live.insert(n) { todo.extend(&next[n]); }
        }
        (live, next)
    } else { reachable(&ids, &names, &nodes, &roots) };
    let written = |n: usize| is_written(&names[n]);
    // The helpers a call of `n` runs before it gets to a written function.
    let helpers = |n: usize| {
        let mut seen = BTreeSet::new();
        let mut todo = vec![n];
        while let Some(n) = todo.pop() {
            if !written(n) && seen.insert(n) {
                todo.extend(&next[n]);
            }
        }
        seen
    };

    let places = sites();
    let place = |code: usize| site_of(&places, code);
    // A closure belongs to the function it is written in.
    let home = |n: usize| {
        let mut at = n;
        for _ in 0..names.len() {
            if let Some((name, span)) = known.get(&names[at]) {
                return (if at == n { name.clone() } else { format!("closure in {}", name) }, *span);
            }
            match nodes.iter().position(|p| p.taken.contains(&names[at])) {
                Some(outer) => at = outer,
                None => break,
            }
        }
        ("a closure".to_string(), Span::new(0, 0))
    };
    let mut traps = BTreeSet::new();
    // Proved contracts are still checked, which costs little and guards against
    // a wrong proof, but such a check is not expected to fail.
    let mut proved: HashMap<Span, bool> = HashMap::new();
    for r in reports {
        *proved.entry(r.span).or_insert(true) &= matches!(r.status, ContractStatus::Proved);
    }
    let mut effects: BTreeMap<(&'static str, String), Effect> = BTreeMap::new();
    for &n in &live {
        let (fn_name, decl) = home(n);
        if known.contains_key(&names[n]) && reach(&next, n).contains(&n) {
            traps.insert(Trap { span: decl, kind: "stack".to_string(), fn_name: fn_name.clone() });
        }
        if !written(n) {
            continue;
        }
        let node = &nodes[n];
        let mut found = Vec::new();
        let mut add = |kind: &str, at: &Option<(String, usize)>| {
            let (fn_name, span) = match at {
                Some((f, code)) => (f.clone(), place(*code).unwrap_or(decl)),
                None => (fn_name.clone(), decl),
            };
            // Whoever calls the function answers for its `requires`, below.
            if kind == "contract" && (required.contains(&span) || proved.get(&span) == Some(&true)) {
                return;
            }
            found.push(Trap { span, kind: kind.to_string(), fn_name });
        };
        for (kind, at) in &node.fails {
            add(kind, at);
        }
        // Each call of a function with `requires` needs a proof for every clause.
        let mut calls: BTreeMap<&String, usize> = BTreeMap::new();
        for (callee, _) in node.calls.iter().filter(|(c, _)| requires.contains_key(c)) {
            *calls.entry(callee).or_default() += requires[callee];
        }
        for (callee, needed) in calls {
            let what = format!("{} -> {}", fn_name, known[callee].0);
            let (yes, no): (Vec<_>, Vec<_>) =
                reports.iter().filter(|r| r.kind == "call" && r.fn_name == what).partition(|r| matches!(r.status, ContractStatus::Proved));
            for r in &no {
                traps.insert(Trap { span: r.span, kind: "contract".to_string(), fn_name: fn_name.clone() });
            }
            if no.is_empty() && yes.len() < needed {
                traps.insert(Trap { span: decl, kind: "contract".to_string(), fn_name: fn_name.clone() });
            }
        }
        for value in node.taken.iter().filter(|v| requires.contains_key(*v)) {
            traps.insert(Trap { span: known[value].1, kind: "contract".to_string(), fn_name: known[value].0.clone() });
        }
        let mut outside: BTreeSet<&String> = node.outside.iter().collect();
        for (callee, at) in &node.calls {
            for h in helpers(ids[callee]) {
                for (kind, own) in &nodes[h].fails {
                    add(kind, if own.is_some() { own } else { at });
                }
                outside.extend(&nodes[h].outside);
            }
        }
        traps.extend(found);
        for name in outside {
            let symbol = externs.get(name).filter(|s| !crate::codegen_c::in_runtime(s));
            let name = externs.get(name).unwrap_or(name);
            let effect = if symbol.is_some() { Some("extern") } else { effect_of(name) };
            for effect in effect.into_iter().chain(effect_too(name)) {
                effects.entry((effect, fn_name.clone())).or_insert(Effect {
                    effect,
                    fn_name: fn_name.clone(),
                    through: match effect {
                        "python" => "CPython".to_string(),
                        "javascript" => "Node.js".to_string(),
                        "network" => if name.starts_with("saanru_tls_") { "TLS" } else { "sockets" }.to_string(),
                        _ if name.starts_with("saanru_rust_") => imports.get(name.as_str()).map_or("Rust".to_string(), String::clone),
                        _ => name.clone(),
                    },
                    span: decl,
                });
            }
        }
    }
    Audit { traps: traps.into_iter().collect(), effects: effects.into_values().collect() }
}
