//! Saanru command line.

// First, for its `println!` and the like.
#[macro_use]
mod output;
mod ast;
mod agent;
mod compute;
mod split;
mod laws;
mod logic;
mod lock;
mod audit;
mod bind;
#[cfg_attr(not(unix), allow(dead_code))]
mod cache;
mod cores;
mod bundle;
mod check_cache;
mod cc;
mod wasi;
mod web;
mod ui;
mod effects;
mod check;
mod decreases;
mod codegen_c;
mod docgen;
mod evidence;
mod export;
mod flags;
mod fmt;
mod guide;
#[cfg_attr(not(unix), allow(dead_code))]
mod inputs;
mod lexer;
mod libc;
mod link;
mod loader;
mod watch;
mod workspace;
mod lsp;
mod manifest;
mod mono;
mod objects;
mod parser;
mod parts;
mod raw;
mod glue;
mod packages;
mod phone;
mod preview;
mod proof;
mod range;
mod registry;
mod schema;
mod share;
mod sizes;
mod sugar;
mod suggest;
mod text;
mod timings;
mod test_cache;
mod toml;
mod interp;
mod incremental;


use check::ContractStatus;
use interp::{ErrorKind, Interp, RunOptions, RuntimeError};
use std::ffi::OsString;
use std::process::ExitCode;
use std::time::Instant;
use timings::{Stage, Timings};

const VERSION: &str = concat!("saanru ", env!("CARGO_PKG_VERSION"));

const USAGE: &str = "\
Saanru - a fast-compiling systems language with checkable contracts

usage:
  saanru help                              show this message
  saanru guide [<topic>...]                print the language on one page, or more on a topic:
                                          vec string map set io async ui app ffi lib registry
                                          packages contracts gpu compute
  saanru compute FILE --map FN -o OUTPUT   compile a typed map (see compute --help)
  saanru laws FILE --require NAME          check named project laws
  saanru agent symbols|symbol|edit|api|api-diff    inspect functions, apply edits and compare package APIs
  saanru schema generate|check             derive JSON record bindings or check wire compatibility
  saanru lock [FILE] [--verify]            record or verify offline build inputs
  saanru version                           print the version
  saanru new <dir> [--ui]                create a package or a desktop and web app
  saanru install [<package>...] [--offline]   install what saanru.toml and interop/ ask for, or
                    add router, router@1.2, ../folder or https://host/x.git#tag
  saanru install npm|pypi|rust [<package>] [--offline]   only packages of JavaScript, Python or
                    Rust; for a crate also [--features <a,b>] [--no-default-features]
  saanru remove <package>... [--offline]      take a package out of saanru.toml
  saanru update [<package>...] [--offline]    take the newest versions that saanru.toml allows
  saanru why <package> [--json]              show a shortest dependency path in the installed project
  saanru workspace list|grants|check|test|install   operate on explicit workspace members
  saanru toolchain exec <command> [arguments]   run with the installed project compiler
  saanru search [<text>] [--json] [--offline]   list the packages in the registry
  saanru publish [--dry-run] [--registry <location>] [--offline]
                    add this package to a registry: a folder or a git repository
  saanru run [<file.snru>] [--no-check] [--json] [--link <lib>] [--cc-flags \"<flags>\"]
                    [--interp] [--stats]   (either one uses the interpreter)
                    [--target <ios-simulator|ios>] [--device <name>]   (on an iPhone or iPad)
                    [<argument>...] [-- <argument>...]   (for the program; after -- also flags)
  saanru build <file.snru> [-o <output>] [--no-check] [--emit-c <path>]
                    [--opt-level <0|1|2|3|s>] [--native] [--lto] [--cc-flags \"<flags>\"]
                    [--memoize] [--parallel] [--gpu <fn,fn>] [--link <lib>]
                    [--lib]   (shared library with a C header and a Python module)
                    [--strict-exports]   (with --lib: every function must be exported)
                    [--target <triple>] [--wasm-imports <name,name>] [--static] [--json]
                    [--require-proved] [--require-contracts] [--no-traps]
                    [--allow-effects <none|print,files,...>]
  saanru bundle [<file.snru>] [-o <folder>] [--target <platform>] [--universal] [--sign <identity>] [--notarize <profile>]
                    [--cc-flags \"<flags>\"] [--json]   (what users install: a signed .app, or a .tar.gz on Linux)
  saanru preview [<file.snru>] [--size <w>x<h>] [--text <percent>] [--camera] [--keyboard] [--dark] [--touch]
                    [--picture <file.png>] [-- <argument>...]   a program in a window of any size, as on a phone
  saanru sizes [<file.snru>] [--from <px>] [--to <px>] [--height <px,px>] [--text <percent,percent>] [--touch] [--json]
                    [-- <argument>...]   what does not fit in windows of every width, with small and large letters
  saanru ui css [--watch]                let Tailwind write the classes in the .snru files as CSS
  saanru lsp [--stdio]                   start the language server on stdio
  saanru bind <header.h> [--only a,b] [--out file.snru] [--cc-flags \"<flags>\"]
                    declare the functions of a C header, also of one such as zlib.h
  saanru doc <file.snru> [--out <dir>]     render documentation from /// and //! comments
  saanru fmt <file.snru> [--write]
  saanru test [<file.snru>] [--json] [--interp]   run zero-argument `test_*` functions
                    [--list] [--filter <text>] [--exact] [--reuse]
                    [--link <lib>] [--cc-flags \"<flags>\"]
  saanru check <file.snru> [--json] [--timings] [--incremental] [--require-proved] [--require-contracts]
                    [--no-traps] [--allow-effects <none|print,files,...>]
                    [--watch] [--max-checks <n>]   (check again after every change)
                    [--lib]   (here and below: the file has no `main`)
  saanru audit <file.snru> [--json] [--lib]        where it may stop with an error, and its effects
  saanru contracts <file.snru> [--json] [--lib]    each contract, and whether it is proved
  saanru proofs <file.snru> [--json] [--lib] [-o <evidence.json>]   what each proof rests on
  saanru proofs <file.snru> --verify <evidence.json>        check it again, from the file alone
";

fn main() -> ExitCode {
    // Those for a program can be any bytes. `flags.rs` refuses the others if they are no text.
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let Some((cmd, args)) = args.split_first() else {
        print!("{}", USAGE);
        return ExitCode::from(2);
    };
    let cmd = cmd.to_string_lossy();
    let cmd = match &*cmd {
        "--help" | "-h" => "help",
        "--version" | "-V" => "version",
        c => c,
    };
    let own = flags::own(args);
    let asks_json = || own.iter().any(|a| a == "--json");
    if cfg!(target_os = "wasi") && !matches!(cmd, "help" | "guide" | "version" | "check" | "contracts" | "proofs" | "run" | "test" | "fmt" | "doc" | "audit") {
        return refuse(asks_json(), &format!("`saanru {cmd}` is unavailable in the WASI compiler"));
    }
    let reads_its_own: Option<fn(&[String]) -> ExitCode> = match cmd {
        "schema" => Some(schema::run),
        "workspace" => Some(workspace::run),
        "compute" => Some(compute::run),
        "agent" => Some(agent::run),
        "laws" => Some(laws::run),
        "lock" => Some(lock::run),
        // For another `saanru`, which may start a program.
        "toolchain" => return workspace::toolchain(args),
        _ => None,
    };
    if let Some(run) = reads_its_own {
        return match flags::texts(args) {
            Ok(args) => run(&args),
            Err(e) => refuse(asks_json(), &e),
        };
    }
    if let Err(close) = flags::command(cmd) {
        let fix = close.map(|c| format!("; did you mean `{}`?", c)).unwrap_or_default();
        eprintln!("error: unknown command `{}`{}\n\n{}", cmd, fix, USAGE);
        return ExitCode::from(2);
    }
    if cmd == "help" || own.iter().any(|a| a == "--help" || a == "-h") {
        if cmd == "install" || cmd == "help" && own == ["install"] {
            println!("{}", packages::HELP);
        } else {
            print!("{}", USAGE);
        }
        return ExitCode::SUCCESS;
    }
    match cmd {
        "remove" | "update" | "search" | "publish" | "why" => return registry::command(cmd, args),
        _ => {}
    }
    let line = match flags::read(cmd, args) {
        Ok(l) => l,
        Err(e) => return refuse(asks_json(), &e),
    };
    if cmd == "bundle" {
        return match bundle::run(&line) {
            Ok(made) if line.has("--json") => {
                let all: Vec<String> = made.iter().map(|p| json_str(&p.display().to_string())).collect();
                println!("{{\"event\":\"bundle\",\"made\":[{}]}}", all.join(","));
                ExitCode::SUCCESS
            }
            Ok(made) => {
                made.iter().for_each(|p| println!("made {}", p.display()));
                ExitCode::SUCCESS
            }
            Err(e) => said(line.has("--json"), &e),
        };
    }
    let json = line.has("--json");
    if cmd == "version" {
        println!("{}", VERSION);
        return ExitCode::SUCCESS;
    }
    if cmd == "guide" {
        return match guide::pages(&line.files) {
            Ok(text) => {
                print!("{}", text);
                ExitCode::SUCCESS
            }
            Err(msg) => refuse(json, &msg),
        };
    }
    if cmd == "run" && line.has("--target") {
        return phone::run(&line).unwrap_or_else(|e| said(json, &e));
    }
    if cmd == "preview" {
        return preview::run(&line).unwrap_or_else(|e| refuse(json, &e));
    }
    if cmd == "sizes" {
        return sizes::run(&line).unwrap_or_else(|e| refuse(json, &e));
    }
    if cmd == "ui" {
        if line.files.first().map(String::as_str) != Some("css") {
            return refuse(json, "`saanru ui` needs to know what to do; write `saanru ui css`");
        }
        return match packages::tailwind::run(line.has("--watch")) {
            Ok(done) => {
                if !done.is_empty() { println!("{}", done); }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {}", e);
                ExitCode::from(1)
            }
        };
    }
    if cmd == "lsp" {
        return lsp::run();
    }
    if cmd == "bind" {
        let only: Option<Vec<String>> =
            line.value("--only").map(|v| v.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect());
        let out_path = line.value("--out");
        let Some(header) = line.files.first() else {
            eprintln!("error: `saanru bind` needs a C header\n\n{}", USAGE);
            return ExitCode::from(2);
        };
        let flags: Vec<String> = line.value("--cc-flags").unwrap_or_default().split_whitespace().map(str::to_string).collect();
        let result = match bind::bind(header, only.as_deref(), &flags) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("error: {}", e);
                return ExitCode::from(1);
            }
        };
        match out_path {
            Some(p) => {
                if let Err(e) = std::fs::write(p, &result.text) {
                    eprintln!("error: cannot write {}: {}", p, e);
                    return ExitCode::from(1);
                }
            }
            None => print!("{}", result.text),
        }
        result.notes.iter().for_each(|n| eprintln!("note: {}", n));
        eprintln!("{} function(s) bound, {} left out", result.emitted, result.skipped);
        return ExitCode::SUCCESS;
    }
    if cmd == "new" {
        let Some(dir) = line.files.first() else {
            eprintln!("error: `saanru new` needs a directory\n\n{}", USAGE);
            return ExitCode::from(2);
        };
        return new_package(dir, line.has("--ui"));
    }
    if cmd == "install" {
        if !line.files.first().is_some_and(|a| packages::is_source(a)) {
            return registry::command(cmd, args);
        }
        return match packages::install(&line, registry::is_offline(&line)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => { eprintln!("error: {e}"); ExitCode::FAILURE }
        };
    }

    if cmd == "check" && line.has("--incremental") { incremental::enable(); }
    if cmd == "check" && line.has("--watch") {
        if cfg!(target_os = "wasi") { return refuse(json, "`--watch` is unavailable in the WASI compiler"); }
        let policies = match Policies::read(&line) {
            Ok(p) => p,
            Err(e) => { eprintln!("error: {}", e); return ExitCode::from(2); }
        };
        let max_checks = match line.value("--max-checks").map(|v| v.parse::<usize>()) {
            None => None,
            Some(Ok(n)) if n > 0 => Some(n),
            Some(_) => { eprintln!("error: --max-checks needs a number above 0"); return ExitCode::from(2); }
        };
        return watch_check(line.files.first().map(String::as_str), json, !line.has("--lib"), &policies, max_checks, line.has("--timings"));
    }

    let mut timings = Timings::new(cmd == "check" && line.has("--timings"));
    // Without a file, fall back to the package manifest in this directory tree. In a
    // package `saanru run -- x` has no file either: `x` is for the program.
    let starts_program = matches!(cmd, "run" | "test");
    let here = || manifest::find(std::path::Path::new("."));
    let package = match line.files.is_empty().then(here).flatten().map(|p| manifest::load_own(&p)) {
        Some(Err(e)) => {
            eprintln!("error: {}", e);
            return ExitCode::from(1);
        }
        Some(Ok(m)) => Some(m),
        None => None,
    };
    let mut for_program = line.program.iter();
    let file = match (&package, line.files.first()) {
        (Some(m), _) => m.entry_path().display().to_string(),
        (None, Some(f)) => f.clone(),
        // As in `saanru run -- f.snru x`.
        (None, None) => match for_program.next().map(|f| flags::text(f)) {
            Some(Ok(f)) => f.to_string(),
            Some(Err(e)) => return refuse(json, &e),
            None => {
                eprintln!("error: no input file and no saanru.toml found\n\n{}", USAGE);
                return ExitCode::from(2);
            }
        },
    };
    // The name of the script comes first, as that of a native program does.
    let program_args: Vec<OsString> = [OsString::from(&file)].into_iter().chain(for_program.cloned()).collect();

    let src = match std::fs::read_to_string(&file) {
        Ok(s) => s,
        // The loader reports this one as JSON.
        Err(_) if json && cmd == "check" => String::new(),
        Err(e) => {
            let is_argument = starts_program && !file.ends_with(".snru") && here().is_some();
            let hint = if is_argument { format!("; what the program of this package gets goes after `--`: `saanru {} -- {}`", cmd, file) } else { String::new() };
            eprintln!("error: cannot read {}: {}{}", file, e, hint);
            return ExitCode::from(1);
        }
    };

    // `doc` renders documentation for one file: no module loading, no checking.
    if cmd == "doc" {
        let toks = match lexer::lex(&src) {
            Ok(t) => t,
            Err(errs) => {
                for e in errs {
                    emit(false, &file, e.span.line, e.span.col, "load", &e.msg);
                }
                return ExitCode::from(1);
            }
        };
        let mut parser = parser::Parser::new(toks);
        let program = match parser.parse_program() {
            Ok(p) => p,
            Err(errs) => {
                for e in errs {
                    emit(false, &file, e.span.line, e.span.col, "load", &e.msg);
                }
                return ExitCode::from(1);
            }
        };
        let markdown = docgen::render(&file, &program);
        match line.value("--out") {
            Some(dir) => {
                if let Err(e) = std::fs::create_dir_all(dir) {
                    eprintln!("error: cannot create {}: {}", dir, e);
                    return ExitCode::from(1);
                }
                let stem = std::path::Path::new(&file)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "module".to_string());
                let out_path = std::path::Path::new(dir).join(format!("{}.md", stem));
                if let Err(e) = std::fs::write(&out_path, markdown) {
                    eprintln!("error: cannot write {}: {}", out_path.display(), e);
                    return ExitCode::from(1);
                }
                println!("wrote {}", out_path.display());
            }
            None => print!("{}", markdown),
        }
        return ExitCode::SUCCESS;
    }

    // `fmt` works on one file only: no module loading, no checking.
    if cmd == "fmt" {
        let toks = match lexer::lex(&src) {
            Ok(t) => t,
            Err(errs) => {
                for e in errs {
                    emit(false, &file, e.span.line, e.span.col, "load", &e.msg);
                }
                return ExitCode::from(1);
            }
        };
        let mut parser = parser::Parser::new(toks);
        let program = match parser.parse_program() {
            Ok(p) => p,
            Err(errs) => {
                for e in errs {
                    emit(false, &file, e.span.line, e.span.col, "load", &e.msg);
                }
                return ExitCode::from(1);
            }
        };
        let formatted = fmt::format_program(&program, &src);
        if !fmt::keeps_meaning(&program, &formatted) {
            eprintln!("error: formatting {} would change the program, so it was left as it is; please report this", file);
            return ExitCode::from(1);
        }
        if line.has("--write") {
            if let Err(e) = std::fs::write(&file, formatted) {
                eprintln!("error: cannot write {}: {}", file, e);
                return ExitCode::from(1);
            }
        } else {
            print!("{}", formatted);
        }
        return ExitCode::SUCCESS;
    }

    let policies = match Policies::read(&line) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {}", e);
            return ExitCode::from(2);
        }
    };
    let need_main = cmd != "test" && !line.has("--lib");
    if cmd == "check" {
        let eligible = !policies.any() && !line.has("--incremental") && !line.has("--timings");
        let cache = eligible.then(|| check_cache::Entry::for_file(&file, need_main)).flatten();
        if let Some(entry) = &cache {
            if let Some(functions) = entry.hit() {
                if json {
                    println!("{}", summary_json(&file, "ok", (0, 0, 0), functions, 0, ""));
                } else { println!("{}: ok", file); }
                return ExitCode::SUCCESS;
            }
            watch::observe_inputs();
        }
        return if check_once(&file, json, need_main, &policies, &mut timings, cache.as_ref()) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }

    let for_page = line.value("--target") == Some("web");
    if for_page { web::enable(); }
    #[allow(unused_mut)]
    let json_to_stderr = cfg!(target_os = "wasi") && cmd == "run";
    let Compiled { program, mut checked } = match compile_as(&file, json, need_main, &mut timings, json_to_stderr) {
        Ok(c) => c,
        Err(code) => return code,
    };

    let mut audited = None;
    if cmd == "audit" || cmd == "build" && policies.need_audit() {
        match audit_program(&file, &program, &checked, line.value("--target")) {
            Ok(a) => audited = Some(a),
            Err(e) => {
                emit(json, &file, 0, 0, "codegen", &e);
                return ExitCode::from(1);
            }
        }
    }
    if cmd == "build" && policies.enforce(&file, json, &program, &checked, audited.as_ref()) > 0 {
        return ExitCode::from(1);
    }

    match cmd {
        "test" => {
            let filter = line.value("--filter");
            let exact = line.has("--exact");
            let names: Vec<String> = program
                .items
                .iter()
                .filter_map(|item| match item {
                    ast::Item::Fn(f)
                        if f.params.is_empty()
                            && !f.is_extern
                            && f.name.rsplit("::").next().map(|n| n.starts_with("test_")).unwrap_or(false) =>
                    {
                        Some(f.name.clone())
                    }
                    _ => None,
                })
                .filter(|name| filter.is_none_or(|text| if exact { name == text } else { name.contains(text) }))
                .collect();
            if line.has("--list") {
                for name in names {
                    if json {
                        println!("{{\"test\":{}}}", json_str(&name));
                    } else {
                        println!("{}", name);
                    }
                }
                return ExitCode::SUCCESS;
            }
            if let Some(text) = filter.filter(|_| names.is_empty()) {
                return refuse(json, &format!("no test matches `{}`; use `--list` to see test names", text));
            }
            if !cfg!(target_os = "wasi") && !line.has("--interp") {
                if let Some(code) = run_native(&file, &line, &program_args, &program, &mut checked, Some(names.clone())) {
                    return code;
                }
            }
            let records = if !cfg!(target_os = "wasi") && line.has("--reuse") {
                test_cache::records(&file, &program, &checked, &names, None)
            } else { Vec::new() };
            let opts = RunOptions::default();
            let root = file.clone();
            let tested = interp::on_stack("spawn test thread", move || {
                interp::ARGS.with(|a| *a.borrow_mut() = program_args);
                let out = Box::new(std::io::BufWriter::new(output::Stdout));
                let mut it = Interp::new(&program, &checked, opts, out);
                let mut failed = 0usize;
                for (i, name) in names.iter().enumerate() {
                    let record = records.get(i).and_then(Option::as_deref);
                    if record.is_some_and(test_cache::hit) {
                        if json { println!("{{\"test\":{},\"status\":\"ok\",\"cached\":true}}", json_str(name)); }
                        else { println!("test {} ... ok (cached)", name); }
                        continue;
                    }
                    let r = it.run_named(name);
                    // What the test printed comes before its result.
                    it.flush();
                    let (why, place) = match r {
                        Ok(interp::Value::Bool(false)) => (b"returned false".to_vec(), None),
                        Ok(_) => {
                            if let Some(path) = record { test_cache::passed(path); }
                            if json {
                                println!("{{\"test\":{},\"status\":\"ok\"}}", json_str(name));
                            } else {
                                println!("test {} ... ok", name);
                            }
                            continue;
                        }
                        Err(e) => ([e.fn_name.as_bytes(), b": ", &e.msg].concat(), Some((runtime_code(&e.kind), e.span))),
                    };
                    failed += 1;
                    let at = place.map(|(code, span)| (code, span.file_name(&root), span.line, span.col));
                    if json {
                        let at = at
                            .map(|(code, f, l, c)| format!(",\"code\":\"{}\",\"file\":{},\"line\":{},\"col\":{}", code, json_str(&f), l, c))
                            .unwrap_or_default();
                        println!("{{\"test\":{},\"status\":\"failed\",\"message\":{}{}}}", json_str(name), json_str(&String::from_utf8_lossy(&why)), at);
                    } else {
                        output::print_parts(&[format!("test {} ... FAILED (", name).as_bytes(), &why, b")\n"]);
                        if let Some((_, f, l, c)) = at.filter(|at| at.2 > 0) {
                            println!("  --> {}:{}:{}", f, l, c);
                        }
                    }
                }
                if json {
                    println!("{{\"tests\":{},\"failed\":{}}}", names.len(), failed);
                } else {
                    println!("{} test(s), {} failed", names.len(), failed);
                }
                failed
            });
            match tested {
                Ok(0) => ExitCode::SUCCESS,
                Ok(_) => ExitCode::from(1),
                Err(_) => {
                    eprintln!("error: test thread panicked");
                    ExitCode::from(3)
                }
            }
        }
        "audit" => {
            let found = audited.as_ref().expect("made above");
            for t in &found.traps {
                let at = t.span.file_name(&file);
                if json {
                    println!(
                        "{{\"event\":\"trap\",\"file\":{},\"line\":{},\"col\":{},\"fn\":{},\"kind\":{}}}",
                        json_str(&at), t.span.line, t.span.col, json_str(&t.fn_name), json_str(&t.kind)
                    );
                } else {
                    println!("{}:{}:{}  {}  may stop: {}", at, t.span.line, t.span.col, t.fn_name, t.kind);
                }
            }
            for e in &found.effects {
                let at = e.span.file_name(&file);
                if json {
                    println!(
                        "{{\"event\":\"effect\",\"file\":{},\"line\":{},\"col\":{},\"fn\":{},\"effect\":{},\"through\":{}}}",
                        json_str(&at), e.span.line, e.span.col, json_str(&e.fn_name), json_str(e.effect), json_str(&e.through)
                    );
                } else {
                    println!("{}:{}:{}  {}  effect: {} ({})", at, e.span.line, e.span.col, e.fn_name, e.effect, e.through);
                }
            }
            print_summary(&file, json, "ok", &program, &checked, audited.as_ref(), true);
            ExitCode::SUCCESS
        }
        "contracts" => {
            if checked.reports.is_empty() {
                // As JSON, no contracts is no lines.
                if !json {
                    println!("no contracts");
                }
            }
            for r in &checked.reports {
                let at = r.span.file_name(&file);
                let status = match r.status {
                    ContractStatus::Proved => format!("proved: {}", r.rule),
                    ContractStatus::Runtime => "runtime-checked".to_string(),
                };
                if json {
                    println!(
                        "{{\"file\":{},\"line\":{},\"col\":{},\"fn\":{},\"kind\":{},\"text\":{},\"status\":{},\"rule\":{},\"role\":{},\"id\":{}}}",
                        json_str(&at),
                        r.span.line,
                        r.span.col,
                        json_str(&r.fn_name),
                        json_str(r.kind),
                        json_str(&r.text),
                        json_str(if matches!(r.status, ContractStatus::Proved) { "proved" } else { "runtime-checked" }),
                        json_str(r.rule),
                        json_str(if r.kind == "requires" { "assumption" } else { "obligation" }),
                        if r.id.is_empty() { "null".to_string() } else { json_str(&r.id) }
                    );
                } else {
                    println!(
                        "{}:{}:{}  {:<8} {:<12} {}  [{}]",
                        at, r.span.line, r.span.col, r.fn_name, r.kind, r.text, status
                    );
                }
            }
            ExitCode::SUCCESS
        }
        "proofs" => {
            if let Some(path) = line.value("--verify") {
                let read = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {}", path, e));
                let found = match read.and_then(|t| lsp::parse(&t).ok_or(format!("{} is not JSON", path))) {
                    Ok(j) => evidence::verify(&program, &checked, &j),
                    Err(e) => Err(vec![e]),
                };
                return match found {
                    Ok(n) => {
                        println!("{}: {} proofs hold", file, n);
                        ExitCode::SUCCESS
                    }
                    Err(wrong) => {
                        wrong.iter().for_each(|w| eprintln!("error: {}", w));
                        ExitCode::from(1)
                    }
                };
            }
            let all = evidence::collect(&program, &checked, &file);
            if let Some(path) = line.value("-o") {
                if let Err(e) = std::fs::write(path, lsp::to_string(&all) + "\n") {
                    eprintln!("error: cannot write {}: {}", path, e);
                    return ExitCode::from(1);
                }
                println!("wrote {}", path);
            } else if json {
                println!("{}", lsp::to_string(&all));
            } else {
                print!("{}", evidence::print(&all));
            }
            ExitCode::SUCCESS
        }
        "build" => {
            let no_check = line.has("--no-check");
            let library = line.has("--lib");
            let wasi = matches!(line.value("--target"), Some("wasm32-wasip1" | "web"));
            if !wasi && line.has("--wasm-imports") {
                return refuse(json, "`--wasm-imports` needs `--target wasm32-wasip1`");
            }
            let wasm_imports = if wasi {
                match wasi::imports(&program, &line) {
                    Ok(names) => names,
                    Err(msg) => return refuse(json, &msg),
                }
            } else { Vec::new() };
            let apple = line.value("--target").map_or(cfg!(target_os = "macos"), |t| t.contains("apple"));
            if apple && line.has("--static") {
                return refuse(json, "`--static` is for Linux targets; leave it out for macOS");
            }
            if library && line.value("--target").is_some_and(phone::is_target) {
                return refuse(json, "`--lib` makes a library that a phone does not load; `saanru bundle --target ios` makes an app");
            }
            let own_name = || package.as_ref().and_then(|m| m.name.clone());
            let stem = || std::path::Path::new(&file).file_stem().map(|s| s.to_string_lossy().to_string());
            let mut out_path =
                line.value("-o").map(str::to_string).or_else(own_name).or_else(stem).unwrap_or_else(|| "a.out".to_string());
            if for_page && !line.has("-o") { out_path = "dist".to_string(); } else if wasi && !line.has("-o") { out_path.push_str(".wasm"); }
            let mut side_files: Vec<(std::path::PathBuf, String)> = Vec::new();
            let mut exports_c = None;
            let mut roots = vec!["saanru_main".to_string()];
            if library {
                // `-o dir/name` gives dir/name.dylib, .h and .py. On Linux the library
                // is dir/libname.so: Python would import a name.so instead of name.py.
                let base = std::path::Path::new(&out_path).with_extension("");
                let stem = base.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let lib = export::identifier(&stem);
                let shared = if apple { base.with_extension("dylib") } else { base.with_file_name(format!("lib{}.so", stem)) };
                let shared_name = shared.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let mut graph = None;
                if export::takes_spans(&program) {
                    let opts = codegen_c::COptions { source_name: file.clone(), library: Some(String::new()), ..Default::default() };
                    match codegen_c::generate(&program, &checked, opts) {
                        Ok(c) => graph = Some(audit::Graph::new(&c)),
                        Err(e) => {
                            emit(json, &file, 0, 0, "codegen", &e);
                            return ExitCode::from(1);
                        }
                    }
                }
                let ex = export::exports(&program, &lib, &shared_name, graph.as_ref());
                for (name, why) in &ex.skipped {
                    eprintln!("note: `{}` is not exported: {}", name, why);
                }
                if !ex.skipped.is_empty() && line.has("--strict-exports") {
                    eprintln!("error: --strict-exports: {} function(s) cannot be exported", ex.skipped.len());
                    return ExitCode::from(1);
                }
                if ex.exported.is_empty() {
                    eprintln!("error: {} has no function that C can call (numbers, bool, strings and buffers of numbers, no generics)", file);
                    return ExitCode::from(1);
                }
                roots = ex.exported.iter().map(|name| format!("{lib}_{name}")).collect();
                side_files.push((base.with_extension("h"), ex.header));
                side_files.push((base.with_file_name(format!("{}.py", lib)), ex.python));
                exports_c = Some(ex.c);
                out_path = shared.display().to_string();
            }
            let emit_c_path = line.value("--emit-c");
            let memoize = line.has("--memoize");
            let parallel = line.has("--parallel");
            let opts = codegen_c::COptions {
                check_contracts: !no_check,
                bounds_checks: !no_check,
                source_name: file.clone(),
                memoize,
                parallel,
                library: exports_c,
                run: None,
                tests: None,
                test_records: Vec::new(),
                tests_linked: false,
                wasm: wasi,
                for_phone: line.value("--target").is_some_and(phone::is_target),
                wasm_imports,
                only: for_page.then(|| effects::reached(&program, &checked)),
                guard_ids: (emit_c_path.is_some() && !no_check).then(|| evidence::lowering_ids(&program, &checked)),
                gpu: line.value("--gpu").map_or(Vec::new(), |v| v.split(',').map(|n| n.trim().to_string()).collect()),
            };
            let on_gpu = !opts.gpu.is_empty();
            let mut c_src = match codegen_c::generate(&program, &checked, opts) {
                Ok(src) => src,
                Err(e) => {
                    emit(json, &file, 0, 0, "codegen", &e);
                    return ExitCode::from(1);
                }
            };
            if for_page {
                let title = own_name().or_else(stem).unwrap_or_default();
                return match web::build(&line, &file, &out_path, &title, &c_src) {
                    Ok(()) => { println!("built {out_path}"); ExitCode::SUCCESS }
                    Err(msg) => refuse(json, &msg),
                };
            }
            if wasi {
                return match wasi::build(&line, &file, &out_path, &c_src) {
                    Ok(()) => { println!("built {out_path}"); ExitCode::SUCCESS }
                    Err(msg) => refuse(json, &msg),
                };
            }
            if let Some(why) = line.value("--target").filter(|t| phone::is_target(t)).and_then(|_| phone::lacks(&c_src)) {
                return refuse(json, why);
            }
            let packages = match packages::native(&file, &program, &checked, &c_src, &roots, line.value("--target"), line.has("--static")) {
                Ok(p) => p,
                Err(e) => { emit(json, &file, 0, 0, "codegen", &e); return ExitCode::FAILURE; }
            };
            c_src.insert_str(0, &packages.defines);
            let out = std::path::Path::new(&out_path);
            let scratch = match Scratch::beside(out, "build") {
                Ok(dir) => dir,
                Err(e) => {
                    eprintln!("error: {}", e);
                    return ExitCode::from(1);
                }
            };
            let c_path = match &emit_c_path {
                Some(p) => std::path::PathBuf::from(p),
                None => scratch.0.join(format!("{}.c", out.file_name().unwrap_or_default().to_string_lossy())),
            };
            if let Err(e) = std::fs::write(&c_path, &c_src) {
                eprintln!("error: cannot write {}: {}", c_path.display(), e);
                return ExitCode::from(1);
            }
            let cc = match cc::compiler() {
                Ok(path) => path,
                Err(why) => {
                    eprintln!("error: {}", why);
                    return ExitCode::from(1);
                }
            };
            let opt_level = line.value("--opt-level").unwrap_or("2");
            let extra: Vec<String> = line.value("--cc-flags").unwrap_or_default().split_whitespace().map(str::to_string).collect();
            let linux = line.value("--target").map_or(cfg!(target_os = "linux"), |t| t.contains("linux"));
            let linked = linked(&file, &line, link::System::of(line.value("--target")));
            // What the C of the program and the sources of packages have in common. pthreads back --parallel and
            // spawn(); harmless on macOS.
            let mut machine: Vec<String> = vec![format!("-O{}", opt_level), "-pthread".to_string()];
            if line.has("--native") {
                machine.push("-march=native".to_string());
            }
            if let Some(target) = line.value("--target") {
                let host_macos = cfg!(target_os = "macos");
                match target {
                    "aarch64-apple-darwin" | "arm64-apple-darwin" => {
                        if !host_macos {
                            eprintln!("error: `-arch arm64` needs a macOS host; use a cross toolchain via CC/--cc-flags");
                            return ExitCode::from(1);
                        }
                        machine.extend(["-arch", "arm64"].map(str::to_string));
                    }
                    "x86_64-apple-darwin" => {
                        if !host_macos {
                            eprintln!("error: `-arch x86_64` needs a macOS host; use a cross toolchain via CC/--cc-flags");
                            return ExitCode::from(1);
                        }
                        machine.extend(["-arch", "x86_64"].map(str::to_string));
                    }
                    _ if phone::is_target(target) => match phone::flags(target) {
                        Ok(flags) => machine.extend(flags),
                        Err(why) => return refuse(json, &why),
                    },
                    "x86_64-unknown-linux-gnu" | "aarch64-unknown-linux-gnu" | "x86_64-unknown-linux-musl" | "aarch64-unknown-linux-musl" => {
                        machine.push(format!("--target={}", target));
                    }
                    other => {
                        eprintln!("error: unsupported target `{}` (known: aarch64-apple-darwin, x86_64-apple-darwin, aarch64-apple-ios, aarch64-apple-ios-sim, x86_64-apple-ios, x86_64-unknown-linux-gnu, aarch64-unknown-linux-gnu, x86_64-unknown-linux-musl, aarch64-unknown-linux-musl, wasm32-wasip1)", other);
                        return ExitCode::from(1);
                    }
                }
            }
            if library {
                machine.extend(["-fPIC", "-fvisibility=hidden"].map(str::to_string));
            } else if packages.addon {
                machine.push("-fPIC".to_string());
            }
            let toolchain = cc::fingerprint(&cc).filter(|_| link::take_sources(&extra).is_some());
            let theirs: Vec<String> = machine.iter().cloned().chain(cc::unwinding(&c_src).iter().map(|f| f.to_string())).collect();
            let objects = match linked.compile(&cc, toolchain.as_deref(), &theirs, &extra) {
                Ok(objects) => objects,
                Err(e) => { emit(json, &file, 0, 0, "codegen", &e); return ExitCode::FAILURE; }
            };
            objects.iter().for_each(|o| eprint!("{}", o.said));
            // The last two are about functions of C that the program chose to call.
            let quiet = ["-Wno-parentheses-equality", "-Wno-format-security", "-Wno-deprecated-declarations"];
            let addon = c_path.with_extension("node");
            let mut how: Vec<OsString> = vec!["-std=c11".into()];
            how.extend(quiet.map(OsString::from));
            how.extend(machine.iter().map(OsString::from));
            // Not for the sources of packages: the linker of macOS does not see that the program uses them then.
            if line.has("--lto") {
                how.push("-flto".into());
            }
            if packages.addon {
                how.extend(cc::addon_flags(!linux).iter().map(OsString::from));
            }
            if library {
                how.push("-shared".into());
            }
            if library && apple {
                // Programs linked with the library look for it under this name, by default
                // the `-o` above: relative, it is only found from the folder of this build.
                // Another one in --cc-flags comes later and counts.
                let dir = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
                let full = dir.canonicalize().map(|d| d.join(out.file_name().unwrap_or_default()));
                how.extend(["-install_name".into(), full.unwrap_or_else(|_| out.to_path_buf()).into()]);
            }
            if no_check {
                // Fast mode: signed overflow wraps instead of being undefined.
                how.push("-fwrapv".into());
            }
            if line.has("--static") {
                how.push("-static".into());
            }
            let mut last = Vec::new();
            if on_gpu && apple {
                let metal_path = c_path.with_extension("metal.m");
                if let Err(e) = std::fs::write(&metal_path, include_str!("../runtime/gpu/metal.m")) {
                    eprintln!("error: cannot write {}: {}", metal_path.display(), e);
                    return ExitCode::from(1);
                }
                how.push("-fobjc-arc".into());
                last.push(metal_path.display().to_string());
                last.extend(["-framework", "Metal", "-framework", "Foundation"].map(str::to_string));
            }
            how.extend([cc::unused_sections(linux, opt_level, extra.iter().map(String::as_str)), cc::stack_guard(linux), cc::unwinding(&c_src)].concat().iter().map(OsString::from));
            last.extend(packages.flags.iter().cloned().chain(linked.libraries()));
            last.extend(cc::system_libraries(linux, &c_src).iter().map(|l| l.to_string()));
            let make = link::Make {
                cc: &cc,
                c: Some(&c_path),
                out: if packages.addon { &addon } else { out },
                object: scratch.0.join("program.o"),
                how,
                linked: &linked,
                objects: &objects,
                cc_flags: &extra,
                last,
            };
            let mut built = make.run_aloud();
            if packages.addon && built.as_ref().is_ok_and(|s| s.success()) {
                built = cc::launcher(&cc, &c_path, &addon, out).status();
                let _ = std::fs::remove_file(&addon);
            }
            match built {
                Ok(st) if st.success() => {
                    println!("built {}", out_path);
                    for (path, text) in &side_files {
                        if let Err(e) = std::fs::write(path, text) {
                            eprintln!("error: cannot write {}: {}", path.display(), e);
                            return ExitCode::from(1);
                        }
                        println!("wrote {}", path.display());
                    }
                    ExitCode::SUCCESS
                }
                Ok(st) => {
                    let hint = if emit_c_path.is_none() { "; --emit-c <path> keeps the C it was given" } else { "" };
                    eprintln!("error: `{}` failed with {}{}", cc.display(), st, hint);
                    ExitCode::from(1)
                }
                Err(e) => {
                    eprintln!("error: cannot run `{}`: {}", cc.display(), e);
                    ExitCode::from(1)
                }
            }
        }
        "run" => {
            let stats = line.has("--stats");
            let opts = RunOptions { check_contracts: !line.has("--no-check"), file: file.clone(), ..RunOptions::default() };
            let start = Instant::now();
            if !cfg!(target_os = "wasi") && !stats && !line.has("--interp") {
                if let Some(code) = run_native(&file, &line, &program_args, &program, &mut checked, None) {
                    return code;
                }
            }
            let main_fails = checked.main_fails;
            let ran = interp::on_stack("spawn interpreter thread", move || {
                interp::ARGS.with(|a| *a.borrow_mut() = program_args);
                let out = Box::new(std::io::BufWriter::new(output::Stdout));
                let mut it = Interp::new(&program, &checked, opts, out);
                let res = it.run_main();
                it.flush();
                // Same exit status as a native build: the low byte of
                // main's integer return value.
                let code = match &res {
                    Ok(interp::Value::Int(n)) => (*n & 0xFF) as u8,
                    Ok(interp::Value::Big(n)) => (*n & 0xFF) as u8,
                    // `main` returned a `Result`.
                    Ok(interp::Value::Enum(r)) if main_fails => match (r.variant.as_str(), &r.payload[0]) {
                        ("Err", e) => {
                            let mut why = Vec::new();
                            e.render(&mut why);
                            output::eprint_parts(&[b"error: ", &why, b"\n"]);
                            1
                        }
                        (_, interp::Value::Int(n)) => (*n & 0xFF) as u8,
                        (_, interp::Value::Big(n)) => (*n & 0xFF) as u8,
                        _ => 0,
                    },
                    Ok(_) => 0,
                    Err(_) => 2,
                };
                (res.map(|_| code), it.stats().clone())
            });
            match ran {
                Ok((Ok(code), st)) => {
                    let elapsed = start.elapsed();
                    if stats {
                        eprintln!(
                            "stats: {} calls, {} contract checks, {:.3} ms",
                            st.function_calls,
                            st.contract_checks,
                            elapsed.as_secs_f64() * 1000.0
                        );
                    }
                    ExitCode::from(code)
                }
                Ok((Err(e), _)) => {
                    if json {
                        let msg = format!("{}: {}", e.fn_name, String::from_utf8_lossy(&e.msg));
                        emit_as(runtime_code(&e.kind), true, &e.span.file_name(&file), e.span.line, e.span.col, "runtime", &msg, json_to_stderr);
                    } else {
                        print_runtime_error(&file, &e);
                    }
                    ExitCode::from(2)
                }
                Err(_) => {
                    eprintln!("error: interpreter thread panicked");
                    ExitCode::from(3)
                }
            }
        }
        _ => unreachable!("`flags::command` knows the others"),
    }
}

/// Refuses a command line, of which nothing was done.
/// What another run of this compiler says of the program has its places already.
fn said(json: bool, msg: &str) -> ExitCode {
    match msg.chars().next() {
        Some('{') => println!("{}", msg),
        _ if msg.starts_with("error[") => eprintln!("{}", msg),
        _ => return refuse(json, msg),
    }
    ExitCode::FAILURE
}

fn refuse(json: bool, msg: &str) -> ExitCode {
    if json {
        emit_as("E_USAGE", true, "", 0, 0, "usage", msg, false);
    } else {
        eprintln!("error: {}", msg);
    }
    ExitCode::from(1)
}

fn new_package(dir: &str, ui: bool) -> ExitCode {
    use std::io::Write;
    let root = std::path::Path::new(dir);
    if root.join(manifest::MANIFEST_FILE).exists() {
        eprintln!("error: {} already has a saanru.toml", dir);
        return ExitCode::from(1);
    }
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "app".to_string());
    // A UI package name also becomes an executable name and a component of the application ID.
    let name = if ui {
        let slug = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-");
        if slug.is_empty() { "app".to_string() } else { slug }
    } else { name };
    let mut manifest = format!("[package]\nname = {}\nversion = \"0.1.0\"\nentry = \"src/main.snru\"\n", toml::quote(&name));
    let main_source;
    let mut files = Vec::new();
    if ui {
        manifest.push_str(&format!("\n[app]\nid = \"com.example.{name}\"\ncategory = \"productivity\"\n\n[ui]\nstyles = [\"src/app.css\"]\n"));
        main_source = include_str!("../examples/ui/starter/src/main.snru").to_string();
        files.push(("src/app.css", include_str!("../examples/ui/starter/src/app.css")));
    } else {
        main_source = format!("fn main() {{\n    println({});\n}}\n", toml::quote(&format!("hello from {name}")));
    }
    files.push(("src/main.snru", &main_source));
    files.push((manifest::MANIFEST_FILE, &manifest));
    if let Err(e) = std::fs::create_dir_all(root.join("src")) {
        eprintln!("error: cannot create {}: {}", root.join("src").display(), e);
        return ExitCode::from(1);
    }
    // Write the manifest last. Only remove files this invocation created if initialization fails.
    let mut created = Vec::new();
    for (file, contents) in files {
        let path = root.join(file);
        let result = std::fs::File::create_new(&path).and_then(|mut f| {
            created.push(path.clone());
            f.write_all(contents.as_bytes())
        });
        if let Err(e) = result {
            for path in created { let _ = std::fs::remove_file(path); }
            eprintln!("error: cannot create {}: {}", path.display(), e);
            return ExitCode::from(1);
        }
    }
    println!("created package `{}` in {}", name, dir);
    ExitCode::SUCCESS
}

fn private_dir(path: &std::path::Path, recursive: bool) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// A directory next to `out` for what a C compiler reads and writes on the way; it
/// goes when this value does. Other files there belong to the user, whatever their
/// names, so nothing is written among them but the output.
pub struct Scratch(pub std::path::PathBuf);

impl Scratch {
    pub fn beside(out: &std::path::Path, what: &str) -> Result<Scratch, String> {
        let dir = out.with_file_name(format!(".saanru-{}-{}", what, std::process::id()));
        std::fs::create_dir(&dir).map_err(|e| format!("cannot write {}: {}", dir.display(), e))?;
        Ok(Scratch(dir))
    }

    pub fn temporary(what: &str) -> Result<Scratch, String> {
        let prefix = format!("saanru-{what}-{}", std::process::id());
        let base = std::env::temp_dir();
        for n in 0u64.. {
            let dir = base.join(format!("{prefix}-{n}"));
            match private_dir(&dir, false) {
                Ok(()) => return Ok(Scratch(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("cannot create {}: {e}", dir.display())),
            }
        }
        unreachable!()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `[link]` of the project and of the packages that the program uses, and `--link`.
fn linked(file: &str, line: &flags::Line, system: link::System) -> link::Linked {
    // The program was loaded with the same packages before.
    let mut linked = registry::graph::of(std::path::Path::new(file)).map_or_else(|_| link::Linked::new(system), |g| g.linked(system));
    linked.libs.extend(line.values("--link").map(str::to_string));
    linked
}

/// Says on stderr that the interpreter runs the program, and why: it is slower, and
/// nothing else shows it. One line, and with `--json` an object like the others.
fn note_interpreter(json: bool, why: &str) {
    let lines: Vec<&str> = why.lines().map(str::trim).filter(|l| !l.is_empty()).take(2).collect();
    let msg = format!("using the interpreter: {}", lines.join(" "));
    if json {
        eprintln!("{{\"event\":\"note\",\"message\":{}}}", json_str(&msg));
    } else {
        eprintln!("note: {}", msg);
    }
}

#[cfg(not(unix))]
fn run_native(
    _: &str,
    line: &flags::Line,
    _: &[OsString],
    _: &ast::Program,
    _: &mut check::Checked,
    _: Option<Vec<String>>,
) -> Option<ExitCode> {
    note_interpreter(line.has("--json"), "native code runs on macOS and Linux only");
    None
}

/// Runs the program, or its `tests`, as native code, replacing this process.
/// Returns when it
/// has to be interpreted instead, or with the exit status of a program that
/// can only run natively and did not build.
#[cfg(unix)]
fn run_native(
    file: &str,
    line: &flags::Line,
    program_args: &[OsString],
    program: &ast::Program,
    checked: &mut check::Checked,
    tests: Option<Vec<String>>,
) -> Option<ExitCode> {
    let json = line.has("--json");
    let no_check = tests.is_none() && line.has("--no-check");
    if no_check {
        // Proofs may rest on contracts that nothing checks now.
        checked.proved_bounds.clear();
        checked.proved_arith.clear();
    }
    let linked = linked(file, line, link::System::HERE);
    let opts = codegen_c::COptions {
        check_contracts: !no_check,
        source_name: file.to_string(),
        run: Some(json),
        test_records: match &tests {
            Some(names) if line.has("--reuse") && line.value("--cc-flags").is_none() && !program.foreign =>
                test_cache::records(file, program, checked, names, Some(&linked)),
            _ => Vec::new(),
        },
        tests_linked: !linked.is_empty(),
        tests,
        ..Default::default()
    };
    let keeps_results = !opts.test_records.is_empty();
    let mut c = codegen_c::generate(program, checked, opts);
    let roots = ["saanru_main".to_string()];
    let packages = match &mut c {
        Ok(c) => match packages::native(file, program, checked, c, &roots, None, false) {
            Ok(p) => {
                c.insert_str(0, &p.defines);
                p
            }
            Err(e) => { emit(json, file, 0, 0, "codegen", &e); return Some(ExitCode::FAILURE); }
        },
        Err(_) => packages::Native::default(),
    };
    let native = c.as_ref().map_err(String::clone).and_then(|c| {
        let cc_flags: Vec<_> = line.value("--cc-flags").unwrap_or_default().split_whitespace().map(str::to_string).collect();
        let build = cache::Build {
            c,
            cc_flags,
            packages: &packages,
            linked: &linked,
        };
        cache::executable(&build)
    });
    drop(packages); // exec replaces this process, so remove the compiler's temporary inputs now.
    let problem = match native {
        Ok(built) => format!("cannot start {}: {}", built.exe.display(), cache::exec(&built, program_args, keeps_results)),
        Err(msg) => msg,
    };
    // The interpreter has no other languages, and few functions of C. Those that a module
    // declares and the program does not call do not matter. A source file does: it may do something
    // before `main`.
    if program.foreign || !linked.sources.is_empty() || c.as_ref().is_ok_and(|c| audit::native_imports(program, c, &roots).iter().any(|s| !interp::knows_extern(s))) {
        if json {
            emit(true, file, 0, 0, "codegen", &problem);
        } else {
            eprintln!("error: {}", problem);
        }
        return Some(ExitCode::from(1));
    }
    note_interpreter(json, &problem);
    None
}

/// What `check` and `build` demand of a program beyond being correct Saanru.
#[derive(Default)]
struct Policies {
    require_proved: bool,
    require_contracts: bool,
    no_traps: bool,
    effects: Option<Vec<String>>,
}

impl Policies {
    fn read(line: &flags::Line) -> Result<Policies, String> {
        let effects = if let Some(list) = line.value("--allow-effects") {
            let list: Vec<String> = list.split(',').map(|e| e.trim().to_string()).filter(|e| !e.is_empty() && e != "none").collect();
            if let Some(e) = list.iter().find(|e| !audit::EFFECTS.contains(&e.as_str())) {
                return Err(format!("unknown effect `{}`; the effects are: {}", e, audit::EFFECTS.join(", ")));
            }
            Some(list)
        } else {
            None
        };
        Ok(Policies {
            require_proved: line.has("--require-proved"),
            require_contracts: line.has("--require-contracts"),
            no_traps: line.has("--no-traps"),
            effects,
        })
    }

    fn any(&self) -> bool {
        self.require_proved || self.require_contracts || self.need_audit()
    }

    fn need_audit(&self) -> bool {
        self.no_traps || self.effects.is_some()
    }

    /// Reports everything that breaks a policy; the result is how many things did.
    fn enforce(&self, file: &str, json: bool, program: &ast::Program, checked: &check::Checked, found: Option<&audit::Audit>) -> usize {
        let mut broken = 0;
        let mut report = |span: ast::Span, msg: String| {
            broken += 1;
            emit(json, &span.file_name(file), span.line, span.col, "verify", &msg);
        };
        // Every `ensures` and every precondition at a call must be proved,
        // not left to run time.
        if self.require_proved {
            for r in &checked.reports {
                if matches!(r.status, ContractStatus::Runtime) && !matches!(r.kind, "requires" | "assert") {
                    report(r.span, format!("contract not proved: {} {} `{}`", r.fn_name, r.kind, r.text));
                }
            }
        }
        if self.require_contracts {
            for f in own_fns(program).filter(|f| f.ensures.is_empty() && !is_entry(f)) {
                report(f.span, format!("no `ensures` on `{}`; state what its result must satisfy", f.name));
            }
        }
        if let (true, Some(found)) = (self.no_traps, found) {
            for t in &found.traps {
                let what = if t.kind == "stack" { "stack, by recursion" } else { &t.kind };
                report(t.span, format!("not proved free of errors: `{}` may stop here ({})", t.fn_name, what));
            }
        }
        if let (Some(allowed), Some(found)) = (&self.effects, found) {
            for e in found.effects.iter().filter(|e| !allowed.iter().any(|a| a == e.effect)) {
                report(e.span, format!("effect not allowed: `{}` has the effect `{}` through `{}`", e.fn_name, e.effect, e.through));
            }
        }
        broken
    }
}

/// The functions of the program itself: no declarations, nothing from `std`.
fn own_fns(program: &ast::Program) -> impl Iterator<Item = &ast::FnDecl> {
    let std = loader::std_files();
    program.items.iter().filter_map(move |i| match i {
        ast::Item::Fn(f) if !f.is_extern && !std.get(f.span.file as usize).copied().unwrap_or(false) => Some(f),
        _ => None,
    })
}

/// Whether the outside runs this function, so nothing uses its result.
fn is_entry(f: &ast::FnDecl) -> bool {
    f.name == "main" || f.params.is_empty() && f.name.rsplit("::").next().is_some_and(|n| n.starts_with("test_"))
}

fn audit_program(file: &str, program: &ast::Program, checked: &check::Checked, target: Option<&str>) -> Result<audit::Audit, String> {
    let c = audit_source(file, program, checked)?;
    let mut found = audit::audit(program, &checked.reports, &c);
    // WebAssembly gets nothing of `[link]`.
    if !matches!(target, Some("wasm32-wasip1" | "web")) {
        let sources = registry::graph::of(std::path::Path::new(file)).map(|g| g.linked(link::System::of(target)).sources).unwrap_or_default();
        // C can run code before `main`, so a source file counts also if nobody calls it.
        found.effects.extend(sources.into_iter().map(|s| audit::Effect {
            effect: "extern",
            fn_name: if s.package.is_empty() { "the project".to_string() } else { s.package },
            through: s.name,
            span: ast::Span { file: ast::file_id(&s.manifest.display().to_string()), line: s.line, col: 1 },
        }));
        found.effects.sort();
    }
    Ok(found)
}

fn audit_source(file: &str, program: &ast::Program, checked: &check::Checked) -> Result<String, String> {
    let has_main = own_fns(program).any(|f| f.name == "main");
    let opts = codegen_c::COptions {
        source_name: file.to_string(),
        check_contracts: true,
        bounds_checks: true,
        library: (!has_main).then(String::new),
        ..Default::default()
    };
    codegen_c::generate(program, checked, opts)
}

fn summary_json(file: &str, status: &str, (proved, unproved, assumed): (usize, usize, usize), fns: usize, specified: usize, more: &str) -> String {
    format!(
            "{{\"event\":\"summary\",\"schema\":1,\"file\":{},\"status\":{},\"contracts\":{{\"proved\":{},\"unproved\":{},\"assumed\":{}}},\"functions\":{},\"with_ensures\":{}{}}}",
            json_str(file), json_str(status), proved, unproved, assumed, fns, specified, more
    )
}

/// The last thing `check` and `audit` print: what was found, and how much of
/// the program that covers.
fn print_summary(file: &str, json: bool, status: &str, program: &ast::Program, checked: &check::Checked, found: Option<&audit::Audit>, details: bool) -> (usize, usize) {
    let count = |assumed: bool, proved: bool| {
        checked.reports.iter().filter(|r| r.kind != "assert" && (r.kind == "requires") == assumed && matches!(r.status, ContractStatus::Proved) == proved).count()
    };
    let (proved, unproved) = (count(false, true), count(false, false));
    let assumed = checked.reports.iter().filter(|r| r.kind == "requires").count();
    let (fns, specified) = own_fns(program).filter(|f| !is_entry(f)).fold((0, 0), |(all, with), f| {
        (all + 1, with + usize::from(!f.ensures.is_empty()))
    });
    let mut effects: Vec<&str> = found.map(|f| f.effects.iter().map(|e| e.effect).collect()).unwrap_or_default();
    effects.dedup();
    if json {
        let more = found.map(|f| {
            let list: Vec<String> = effects.iter().map(|e| json_str(e)).collect();
            format!(",\"traps\":{},\"effects\":[{}]", f.traps.len(), list.join(","))
        });
        println!("{}", summary_json(file, status, (proved, unproved, assumed), fns, specified, &more.unwrap_or_default()));
        return (fns, specified);
    }
    println!("{}: {}", file, status);
    if details {
        println!("  contracts: {} proved, {} checked at run time, {} assumed (requires)", proved, unproved, assumed);
        println!("  functions with `ensures`: {} of {}", specified, fns);
        if let Some(f) = found {
            println!("  places that may stop with an error: {}", f.traps.len());
            println!("  effects: {}", if effects.is_empty() { "none".to_string() } else { effects.join(", ") });
        }
    }
    (fns, specified)
}

/// A stable code per diagnostic, derived from the phase and the message.
/// The messages are defined in this crate, so the mapping is maintained
/// next to them; unknown messages fall back to the phase's code. What stands
/// in backticks comes from the program and never decides. `tests/fail/codes.txt`
/// holds the code of every failing example.
pub fn diagnostic_code(phase: &str, msg: &str) -> &'static str {
    // What `ui { }` can have in it, whatever words it uses.
    if phase == "ui style" {
        return "E_UI_STYLE";
    }
    if phase == "ui" {
        return "E_UI";
    }
    // Everything the lexer and parser report, whatever words it uses.
    if phase == "load" && (msg.starts_with("expected") || msg.starts_with("unexpected") || msg.contains("literal")) {
        return "E_SYNTAX";
    }
    // With the words of another compiler in it.
    if phase == "codegen" && msg.contains('\n') {
        return "E_CODEGEN";
    }
    // The manifest is right, and a package or the compiler for it is missing.
    if phase == "load" && (msg.ends_with("; run `saanru install`") || msg.starts_with("this project requires Saanru ")) {
        return "E_LOAD";
    }
    if msg.starts_with("use of moved value") {
        return "E_MOVED_VALUE";
    }
    if msg.contains("non-exhaustive match") {
        return "E_NOT_EXHAUSTIVE";
    }
    if msg.contains("does not fit in") {
        return "E_LITERAL_RANGE";
    }
    if msg.starts_with("contract not proved") {
        return "E_UNPROVED_CONTRACT";
    }
    if msg.starts_with("not proved free of errors") {
        return "E_UNPROVED_TRAP";
    }
    if msg.starts_with("no `ensures`") {
        return "E_MISSING_CONTRACT";
    }
    let own: String = msg.split('`').step_by(2).collect::<Vec<_>>().join("`");
    let msg = own.as_str();
    if msg.starts_with("precondition of") || msg.starts_with("loop invariant") {
        return "E_CONTRACT";
    }
    if msg.contains(" to a thread: ") || msg.starts_with("a thread that captures") {
        return "E_THREAD";
    }
    if msg.starts_with("cannot infer") {
        return "E_CANNOT_INFER";
    }
    if msg.starts_with("cannot mutate") || msg.starts_with("cannot assign to") {
        return "E_IMMUTABLE";
    }
    if msg.starts_with("effect not allowed") || msg.starts_with("package ` requires service `") {
        return "E_EFFECT";
    }
    if msg.contains("borrow") {
        return "E_BORROW";
    }
    if msg.contains("expected") && msg.contains("found") {
        return "E_TYPE_MISMATCH";
    }
    if msg.starts_with("unknown variable")
        || msg.starts_with("unknown function")
        || msg.starts_with("unknown struct")
        || msg.starts_with("unknown enum")
        || msg.starts_with("unknown trait")
        || msg.starts_with("unknown extern")
        || msg.starts_with("unknown package export")
    {
        return "E_UNKNOWN_NAME";
    }
    if msg.starts_with("duplicate") || msg.contains(" is already declared") {
        return "E_DUPLICATE";
    }
    if msg.contains("argument(s)") || msg.contains("takes") && msg.contains("argument") {
        return "E_ARITY";
    }
    if msg.contains("unresolved") {
        return "E_UNRESOLVED";
    }
    if msg.contains("is not supported") || msg.contains("not supported yet") {
        return "E_UNSUPPORTED";
    }
    if phase == "load" && !msg.starts_with("cannot ") {
        return "E_SYNTAX";
    }
    match phase {
        "load" => "E_LOAD",
        "mono" => "E_MONO",
        "codegen" => "E_CODEGEN",
        "runtime" => "E_RUNTIME",
        _ => "E_CHECK",
    }
}

fn emit(json: bool, file: &str, line: usize, col: usize, phase: &str, msg: &str) {
    emit_as(diagnostic_code(phase, msg), json, file, line, col, phase, msg, false);
}

fn emit_as(code: &str, json: bool, file: &str, line: usize, col: usize, phase: &str, msg: &str, json_to_stderr: bool) {
    // The messages of rustc say themselves where it is.
    let told = if line == 0 { place_in(msg) } else { None };
    let (file, line, col) = told.unwrap_or((file, line, col));
    if json {
        let diagnostic = format!(
            "{{\"file\":{},\"line\":{},\"col\":{},\"phase\":{},\"code\":{},\"message\":{}{}}}",
            json_str(file),
            line,
            col,
            json_str(phase),
            json_str(code),
            json_str(msg),
            fix_in(msg).map(|fix| format!(",\"hint\":{}", json_str(fix))).unwrap_or_default()
        );
        // The browser can distinguish diagnostics from arbitrary program output by stream.
        if json_to_stderr { eprintln!("{}", diagnostic); }
        else { println!("{}", diagnostic); }
    } else {
        if told.is_some() {
            return eprintln!("error[{}]: {}", code, msg);
        }
        eprintln!("error[{}]: {}\n  --> {}:{}:{}", code, msg, file, line, col);
        if let Some(snippet) = source_snippet(file, line, col) {
            eprintln!("{}", snippet);
        }
    }
}

/// The first `--> file.snru:line:col` in a message.
fn place_in(msg: &str) -> Option<(&str, usize, usize)> {
    msg.lines().filter_map(|l| l.trim_start().strip_prefix("--> ")).find_map(|place| {
        let mut parts = place.trim_end().rsplitn(3, ':');
        let (col, line, file) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?);
        file.ends_with(".snru").then_some((file, line, col))
    })
}

/// The suggested fix, which messages put after a semicolon. One in backticks is code,
/// as in `[i64; 2]`.
fn fix_in(msg: &str) -> Option<&str> {
    let mut ends = msg.match_indices("; ").map(|(at, _)| at);
    let at = ends.find(|at| msg[..*at].matches('`').count() % 2 == 0)?;
    Some(&msg[at + 2..])
}

/// The offending source line with a caret, when the file is readable.
fn source_snippet(file: &str, line: usize, col: usize) -> Option<String> {
    if line == 0 {
        return None;
    }
    let src = loader::read_module(std::path::Path::new(file)).ok()?;
    let text = lexer::source_lines(&src).nth(line - 1)?.1;
    if text.trim().is_empty() {
        return None;
    }
    let gutter = line.to_string();
    let pad = " ".repeat(gutter.len());
    let caret_col = col.max(1);
    Some(format!(
        "{} |\n{} | {}\n{} | {}^",
        pad,
        gutter,
        text.replace('\t', "    "),
        pad,
        " ".repeat(caret_col.saturating_sub(1))
    ))
}

fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn runtime_code(kind: &ErrorKind) -> &'static str {
    match kind {
        ErrorKind::Type => "E_RUNTIME_TYPE",
        ErrorKind::Bounds => "E_RUNTIME_BOUNDS",
        ErrorKind::DivZero => "E_RUNTIME_DIV_ZERO",
        ErrorKind::Overflow => "E_RUNTIME_OVERFLOW",
        ErrorKind::Contract => "E_RUNTIME_CONTRACT",
        ErrorKind::StackOverflow => "E_RUNTIME_STACK",
        ErrorKind::Deadlock => "E_RUNTIME_DEADLOCK",
        ErrorKind::Stopped | ErrorKind::Unsupported | ErrorKind::NativeOnly | ErrorKind::Jump => "E_RUNTIME_UNSUPPORTED",
    }
}

fn print_runtime_error(file: &str, e: &RuntimeError) {
    let file = &e.span.file_name(file);
    let kind = e.kind.text();
    let code = runtime_code(&e.kind);
    output::eprint_parts(&[format!("runtime error[{}] ({}) in `{}`: ", code, kind, e.fn_name).as_bytes(), &e.msg, b"\n"]);
    if e.span.line == 0 {
        return;
    }
    eprintln!("  --> {}:{}:{}", file, e.span.line, e.span.col);
    if let Some(snippet) = source_snippet(file, e.span.line, e.span.col) {
        eprintln!("{}", snippet);
    }
}

pub struct Compiled {
    pub program: ast::Program,
    pub checked: check::Checked,
}

pub struct Diag {
    pub file: String,
    pub line: usize,
    pub col: usize,
    pub phase: &'static str,
    pub msg: String,
}

/// Front end: load modules, desugar impls, monomorphize and check.
/// `source` overrides the root file's contents (an unsaved editor buffer).
pub fn analyze(file: &str, source: Option<&str>) -> Result<Compiled, Vec<Diag>> {
    analyze_inner(file, source, true)
}

/// `need_main` is false for `saanru test`, where test files need no `main`.
fn analyze_inner(file: &str, source: Option<&str>, need_main: bool) -> Result<Compiled, Vec<Diag>> {
    analyze_overlay(file, source, need_main, None)
}

/// The front end for a program at `file` of which nothing is left out, or what is wrong and
/// where.
#[cfg(not(target_os = "wasi"))]
pub(crate) fn analyze_whole(file: &str, source: &str) -> Result<(ast::Program, check::Checked), Vec<(String, usize, String)>> {
    range::reset_solver();
    let place = |d: Diag| (d.file, d.line, d.msg);
    let graph = registry::graph::of(std::path::Path::new(file)).map_err(|p| vec![(p.file.display().to_string(), p.line, p.msg)])?;
    let program = loader::load(std::path::Path::new(file), Some(source), &graph, None);
    let program = program.map_err(|errs| errs.into_iter().map(|e| (e.file, e.line, e.msg)).collect::<Vec<_>>())?;
    lowered(file, program, &graph, |program| finish(file, program, &mut Timings::default())).map(|c| (c.program, c.checked)).map_err(|errs| errs.into_iter().map(place).collect())
}

fn analyze_overlay(file: &str, source: Option<&str>, need_main: bool, overlay: Option<(&std::path::Path, &str)>) -> Result<Compiled, Vec<Diag>> {
    analyze_timed(file, source, need_main, overlay, &mut Timings::default())
}

fn analyze_timed(file: &str, source: Option<&str>, need_main: bool, overlay: Option<(&std::path::Path, &str)>, timings: &mut Timings) -> Result<Compiled, Vec<Diag>> {
    range::reset_solver();
    let mut diags: Vec<Diag> = Vec::new();

    // Dependencies come from the nearest saanru.toml.
    let graph = match registry::graph::of(std::path::Path::new(file)) {
        Ok(g) => g,
        Err(p) => {
            let col = usize::from(p.line > 0);
            diags.push(Diag { file: p.file.display().to_string(), line: p.line, col, phase: "load", msg: p.msg });
            return Err(diags);
        }
    };
    let program = match loader::load(std::path::Path::new(file), source, &graph, overlay) {
        Ok(p) => p,
        Err(errs) => {
            for e in errs {
                diags.push(Diag { file: e.file, line: e.line, col: e.col, phase: "load", msg: e.msg });
            }
            return Err(diags);
        }
    };
    check_loaded(file, program, need_main, &graph, timings)
}

/// Goes on with `program` after `ui { }` is gone from it, and says what is wrong in its words.
fn lowered<T>(file: &str, mut program: ast::Program, graph: &registry::graph::Graph, then: impl FnOnce(ast::Program) -> Result<T, Vec<Diag>>) -> Result<T, Vec<Diag>> {
    let has_ui = program.ui;
    bundle::fill(&mut program, file);
    let said = match ui::lower(&mut program, file, graph) {
        Ok(said) => {
            said.notes.iter().for_each(|n| eprintln!("note: {}", n));
            said
        }
        Err(errors) => {
            return Err(errors.into_iter().map(|e| {
                let (file, line, col) = match e.at {
                    ui::At::Program(span) => (span.file_name(file), span.line, span.col),
                    ui::At::File(file, line) => (file, line, 1),
                };
                Diag { file, line, col, phase: if e.is_style { "ui style" } else { "ui" }, msg: e.msg }
            }).collect());
        }
    };
    then(program).map_err(|mut errors| {
        if has_ui {
            errors.iter_mut().for_each(|e| {
                if let Some((span, msg)) = ui::of_source(&e.msg, &e.file, &said) {
                    (e.file, e.line, e.col, e.msg) = (span.file_name(file), span.line, span.col, msg);
                }
                e.msg = ui::plain(&e.msg, &said, |span| span.line == e.line && span.col == e.col && span.file_name(file) == e.file);
            });
        }
        errors
    })
}

fn check_loaded(file: &str, program: ast::Program, need_main: bool, graph: &registry::graph::Graph, timings: &mut Timings) -> Result<Compiled, Vec<Diag>> {
    lowered(file, program, graph, |program| check_lowered(file, program, need_main, graph, timings))
}

/// The empty entry point used when checking a library on its own.
fn empty_main() -> ast::FnDecl {
    ast::FnDecl {
        name: "main".to_string(),
        doc: Vec::new(),
        c_symbol: None,
        foreign: None,
        is_extern: false,
        is_async: false,
        type_params: Vec::new(),
        params: Vec::new(),
        ret: ast::Type::Unit,
        refined_params: Vec::new(),
        refined_result: false,
        requires: Vec::new(),
        ensures: Vec::new(),
        decreases: Vec::new(),
        body: ast::Block { stmts: Vec::new(), span: ast::Span::default() },
        span: ast::Span::default(),
    }
}

fn check_lowered(file: &str, mut program: ast::Program, need_main: bool, graph: &registry::graph::Graph, timings: &mut Timings) -> Result<Compiled, Vec<Diag>> {
    if !need_main && !program.items.iter().any(|i| matches!(i, ast::Item::Fn(f) if f.name == "main")) {
        program.items.push(ast::Item::Fn(empty_main()));
    }
    // Messages mention what the library has, so an error is looked for in all of the modules
    // that the program uses.
    let mut used = program.clone();
    loader::prune(&mut used, file);
    let compiled = finish(file, used, timings).or_else(|errors| {
        timings.stage(Some(Stage::LoadResolve));
        // For a program without errors this is a mistake in `prune`, which only takes time.
        if std::env::var_os("SAANRU_DEBUG").is_some() {
            errors.iter().for_each(|e| eprintln!("debug: again with all of the library, {}:{}: {}", e.file, e.line, e.msg));
        }
        loader::drop_modules(&mut program);
        // The library has functions that use other languages.
        program.foreign = true;
        finish(file, program, timings)
    })?;
    if graph.packages.iter().any(|p| p.effects.is_some()) {
        timings.stage(Some(Stage::Audit));
        package_effects(file, graph, &compiled)?;
    }
    Ok(compiled)
}

/// A package's ceiling follows actual calls across imports and generated helpers.
/// Roots are all instantiated functions of that package, including its library entry.
fn package_effects(file: &str, graph: &registry::graph::Graph, compiled: &Compiled) -> Result<(), Vec<Diag>> {
    use std::collections::BTreeSet;
    let c = audit_source(file, &compiled.program, &compiled.checked).map_err(|msg|
        vec![Diag { file: file.to_owned(), line: 0, col: 0, phase: "codegen", msg }])?;
    let mut roots: Vec<BTreeSet<String>> = vec![BTreeSet::new(); graph.packages.len()];
    for f in own_fns(&compiled.program) {
        let Some(index) = compiled.program.file_packages.get(&f.span.file) else {
            return Err(vec![Diag { file: f.span.file_name(file), line: f.span.line, col: f.span.col,
                phase: "verify", msg: format!("cannot determine the package of `{}` for the effect audit", f.name) }]);
        };
        roots[*index].insert(f.name.clone());
    }
    let mut errors = Vec::new();
    for (pkg, names) in graph.packages.iter().zip(roots) {
        let Some(allowed) = &pkg.effects else { continue };
        if names.is_empty() { continue; }
        let found = audit::audit_from(&compiled.program, &compiled.checked.reports, &c, Some(&names));
        for e in found.effects.iter().filter(|e| !allowed.iter().any(|n| n == e.effect)) {
            let pkg_name = if pkg.name.is_empty() { "project" } else { &pkg.name };
            errors.push(Diag { file: e.span.file_name(file), line: e.span.line, col: e.span.col, phase: "verify",
                msg: format!("effect not allowed: package `{pkg_name}` reaches `{}` in `{}` through `{}`", e.effect, e.fn_name, e.through) });
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// The front end after loading: from the names in a program to its types and proofs.
fn finish(file: &str, mut program: ast::Program, timings: &mut Timings) -> Result<Compiled, Vec<Diag>> {
    timings.stage(Some(Stage::DesugarMono));
    let has_ui = program.ui;
    let mut diags: Vec<Diag> = Vec::new();
    let push = |diags: &mut Vec<Diag>, span: ast::Span, phase: &'static str, msg: String| {
        diags.push(Diag { file: span.file_name(file), line: span.line, col: span.col, phase, msg });
    };
    for (span, msg) in sugar::desugar(&mut program) {
        push(&mut diags, span, "check", msg);
    }
    if !diags.is_empty() {
        return Err(diags);
    }
    let mut registry = match mono::desugar_impls(&mut program) {
        Ok(r) => r,
        Err(errs) => {
            for e in errs {
                push(&mut diags, e.span, "mono", e.msg);
            }
            return Err(diags);
        }
    };
    // Checking may infer type arguments that were left out; the program is then
    // expanded again with them, until a round finds nothing new. A round only looks at
    // functions that are new or for which the last one found something.
    let source = program;
    let mut rounds = 0;
    let mut expanded = mono::Expanded::new(&registry);
    let mut drafts = check::Drafts::default();
    let (mut program, last) = loop {
        timings.stage(Some(Stage::DesugarMono));
        let mut program = match expanded.monomorphize(&source, &mut registry) {
            Ok(p) => p,
            Err(errs) => {
                for e in errs {
                    push(&mut diags, e.span, "mono", e.msg);
                }
                return Err(diags);
            }
        };
        timings.stage(Some(Stage::CheckDraft));
        let mut draft = drafts.round(&program, &registry, false);
        if draft.found.is_empty() && draft.missing.is_empty() {
            // What a copy cannot do with its type matters only if something calls it.
            let idle = if draft.is_right { Default::default() } else { drafts.blame(&registry).idle(&loader::std_files()) };
            if !idle.is_empty() {
                program.items.retain(|i| !matches!(i, ast::Item::Fn(f) if idle.contains(&f.name)));
                draft = drafts.round(&program, &registry, true);
            }
            // `s.len()` on a string is `str_len(s)`.
            if !draft.string_methods.is_empty() {
                check::apply_string_methods(&mut program, &draft.string_methods);
                drafts.forget_string_methods();
                draft = drafts.round(&program, &registry, true);
            }
            break (program, draft);
        }
        rounds += 1;
        if rounds > 100 {
            let (name, span) = draft.found.into_keys().next().unwrap_or_else(|| (draft.missing.into_iter().next().map_or_else(String::new, |(of, _)| of), ast::Span::default()));
            push(&mut diags, span, "mono", format!("type arguments keep growing in `{}`; write them out", name));
            return Err(diags);
        }
        drafts.forget(draft.found.keys().map(|(name, _)| name));
        expanded.keep(program, &draft.found);
        registry.inferred.extend(draft.found);
        registry.copies.wanted.extend(draft.missing);
        registry.decided.extend(draft.decided);
    };
    let last = drafts.finish(&mut program, last);
    drop(expanded);
    // To prove takes longer than all the rest, so only the last round does.
    timings.stage(Some(Stage::CheckProve));
    match check::check(&program, &registry, last) {
        Ok(checked) => {
            if has_ui {
                for (span, msg) in effects::of_views(&program, &checked) {
                    push(&mut diags, span, "ui", msg);
                }
            }
            if web::is_on() {
                for (span, msg) in effects::of_pages(&program, &checked) {
                    push(&mut diags, span, "check", msg);
                }
            }
            if diags.is_empty() { Ok(Compiled { program, checked }) } else { Err(diags) }
        }
        Err((errs, blame)) => {
            let library = loader::std_files();
            for e in errs {
                let Some(calls) = blame.at_calls(e.span, &e.msg, &library) else {
                    push(&mut diags, e.span, "check", e.msg);
                    continue;
                };
                for (span, msg) in calls {
                    // A method of the library can fail in several others that it calls.
                    if !diags.iter().any(|d| (d.line, d.col) == (span.line, span.col) && d.file == span.file_name(file)) {
                        push(&mut diags, span, "check", msg);
                    }
                }
            }
            Err(diags)
        }
    }
}

fn compile_as(file: &str, json: bool, need_main: bool, timings: &mut Timings, json_to_stderr: bool) -> Result<Compiled, ExitCode> {
    let result = analyze_timed(file, None, need_main, None, timings);
    timings.stage(None);
    match result {
        Ok(c) => Ok(c),
        Err(diags) => {
            for d in &diags {
                emit_as(diagnostic_code(d.phase, &d.msg), json, &d.file, d.line, d.col, d.phase, &d.msg, json_to_stderr);
            }
            Err(ExitCode::from(1))
        }
    }
}

/// `saanru check`: reports every error and everything that breaks a policy, then
/// the summary. This is the only place that decides whether a check passed.
fn check_once(file: &str, json: bool, need_main: bool, policies: &Policies, timings: &mut Timings, cache: Option<&check_cache::Entry>) -> bool {
    let Ok(Compiled { program, checked }) = compile_as(file, json, need_main, timings, false) else { return false };
    let mut audited = None;
    if policies.need_audit() {
        timings.stage(Some(Stage::Audit));
        let result = audit_program(file, &program, &checked, None);
        timings.stage(None);
        match result {
            Ok(a) => audited = Some(a),
            Err(e) => {
                emit(json, file, 0, 0, "codegen", &e);
                return false;
            }
        }
    }
    let ok = policies.enforce(file, json, &program, &checked, audited.as_ref()) == 0;
    let (functions, specified) = print_summary(file, json, if ok { "ok" } else { "rejected" }, &program, &checked, audited.as_ref(), policies.any());
    if let Some(entry) = cache {
        if ok && specified == 0 && checked.reports.is_empty() && !program.ui && !program.foreign && !range::used_solver() {
            entry.save(functions);
        }
    }
    ok
}

/// Resolve the implicit entry inside each watch cycle, so the package can change its
/// entry, disappear, or acquire a nearer manifest without restarting the process.
fn check_entry(file: Option<&str>) -> Result<String, ExitCode> {
    if let Some(file) = file { return Ok(file.to_string()); }
    let Some(path) = manifest::find(std::path::Path::new(".")) else {
        eprintln!("error: no input file and no saanru.toml found\n\n{}", USAGE);
        return Err(ExitCode::from(2));
    };
    manifest::load_own(&path).map(|m| m.entry_path().display().to_string()).map_err(|e| {
        eprintln!("error: {}", e);
        ExitCode::FAILURE
    })
}

/// A content change always runs the full checker and all requested policies.
fn watch_check(explicit: Option<&str>, json: bool, need_main: bool, policies: &Policies, max_checks: Option<usize>, measure: bool) -> ExitCode {
    let mut checks = 0usize;
    let mut changed: Option<std::time::SystemTime> = None;
    loop {
        let t0 = std::time::Instant::now();
        let mut timings = Timings::new(measure);
        ast::reset_source_locations();
        watch::start();
        let (file, code) = match check_entry(explicit) {
            Ok(file) => {
                let path = std::path::Path::new(&file);
                watch::note(path);
                let ok = match (!json).then(|| watch::read_to_string(path)) {
                    Some(Err(e)) => {
                        eprintln!("error: cannot read {}: {}", file, e);
                        // A file that was never there is a mistake in the command.
                        if checks == 0 { return ExitCode::FAILURE; }
                        false
                    }
                    _ => check_once(&file, json, need_main, policies, &mut timings, None),
                };
                (file, if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE })
            }
            Err(code) if checks == 0 => return code,
            Err(code) => (String::from(manifest::MANIFEST_FILE), code),
        };
        drop(timings);
        if let Some(d) = changed.and_then(|at| at.elapsed().ok()) {
            eprintln!("[saanru watch] edit-to-diagnostic: {:.2} ms", d.as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[saanru watch] checked {} in {:.2} ms ({})",
            file,
            t0.elapsed().as_secs_f64() * 1000.0,
            if code == ExitCode::SUCCESS { "ok" } else { "errors" }
        );
        checks += 1;
        if max_checks.is_some_and(|max| checks >= max) {
            return code;
        }
        changed = Some(watch::wait_for_change());
    }
}
