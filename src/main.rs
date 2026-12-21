//! Krait command line.

mod ast;
mod check;
mod codegen_c;
mod interp;
mod lexer;
mod parser;

use check::{CheckError, ContractStatus};
use interp::{ErrorKind, Interp, RunOptions, RuntimeError};
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "\
Krait 0.1 - a fast-compiling systems language with checkable contracts

usage:
  krait run <file.kr> [--no-check] [--stats]
  krait build <file.kr> [-o <output>] [--no-check] [--emit-c <path>]
                    [--opt-level <0|1|2|3|s>] [--native] [--lto] [--cc-flags \"<flags>\"]
                    [--memoize] [--parallel]
  krait check <file.kr>
  krait contracts <file.kr>
";

struct Diag {
    file: String,
    line: usize,
    col: usize,
    msg: String,
}

fn render(d: &Diag) -> String {
    format!("error: {}\n  --> {}:{}:{}", d.msg, d.file, d.line, d.col)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        print!("{}", USAGE);
        return ExitCode::from(2);
    }
    let cmd = args[0].clone();
    let file = args.iter().skip(1).find(|a| !a.starts_with("--")).cloned();
    let flags: Vec<String> = args.iter().filter(|a| a.starts_with("--")).cloned().collect();

    let file = match file {
        Some(f) => f,
        None => {
            eprintln!("error: no input file\n\n{}", USAGE);
            return ExitCode::from(2);
        }
    };

    let src = match std::fs::read_to_string(&file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: cannot read {}: {}", file, e);
            return ExitCode::from(1);
        }
    };

    // Front end.
    let toks = match lexer::lex(&src) {
        Ok(t) => t,
        Err(errs) => {
            for e in errs {
                eprintln!("{}", render(&Diag { file: file.clone(), line: e.span.line, col: e.span.col, msg: e.msg }));
            }
            return ExitCode::from(1);
        }
    };
    let mut p = parser::Parser::new(toks);
    let program = match p.parse_program() {
        Ok(p) => p,
        Err(errs) => {
            for e in errs {
                eprintln!("{}", render(&Diag { file: file.clone(), line: e.span.line, col: e.span.col, msg: e.msg }));
            }
            return ExitCode::from(1);
        }
    };
    let checked = match check::check(&program) {
        Ok((c, _)) => c,
        Err(errs) => {
            for e in errs {
                eprintln!("{}", render(&Diag { file: file.clone(), line: e.span.line, col: e.span.col, msg: e.msg }));
            }
            return ExitCode::from(1);
        }
    };

    match cmd.as_str() {
        "check" => {
            println!("{}: ok", file);
            ExitCode::SUCCESS
        }
        "contracts" => {
            if checked.reports.is_empty() {
                println!("no contracts");
            }
            for r in &checked.reports {
                let status = match r.status {
                    ContractStatus::Proved => "proved",
                    ContractStatus::Runtime => "runtime-checked",
                };
                println!(
                    "{}:{}:{}  {:<8} {:<12} {}  [{}]",
                    file, r.span.line, r.span.col, r.fn_name, r.kind, r.text, status
                );
            }
            ExitCode::SUCCESS
        }
        "build" => {
            let no_check = flags.iter().any(|f| f == "--no-check");
            let out_path = flag_value(&args, "-o").unwrap_or_else(|| {
                let stem = std::path::Path::new(&file)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "a.out".to_string());
                stem
            });
            let emit_c_path = flag_value(&args, "--emit-c");
            let memoize = flags.iter().any(|f| f == "--memoize");
            let parallel = flags.iter().any(|f| f == "--parallel");
            let opts = codegen_c::COptions {
                check_contracts: !no_check,
                bounds_checks: !no_check,
                source_name: file.clone(),
                memoize,
                parallel,
            };
            let c_src = match codegen_c::generate(&program, &checked, opts) {
                Ok(src) => src,
                Err(e) => {
                    eprintln!("error: codegen: {}", e);
                    return ExitCode::from(1);
                }
            };
            let c_path = match &emit_c_path {
                Some(p) => p.clone(),
                None => format!("{}.c", out_path),
            };
            if let Err(e) = std::fs::write(&c_path, &c_src) {
                eprintln!("error: cannot write {}: {}", c_path, e);
                return ExitCode::from(1);
            }
            let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
            let opt_level = flag_value(&args, "--opt-level").unwrap_or_else(|| "2".to_string());
            let native = flags.iter().any(|f| f == "--native");
            let lto = flags.iter().any(|f| f == "--lto");
            let extra = flag_value(&args, "--cc-flags").unwrap_or_default();
            let mut cmd = std::process::Command::new(&cc);
            cmd.args(["-std=c11", &format!("-O{}", opt_level), "-o", &out_path, &c_path, "-lm"]);
            if native {
                cmd.arg("-march=native");
            }
            if parallel {
                cmd.arg("-pthread");
            }
            if lto {
                cmd.arg("-flto");
            }
            if no_check {
                // Fast mode: signed overflow wraps instead of being undefined.
                cmd.arg("-fwrapv");
            }
            for f in extra.split_whitespace() {
                cmd.arg(f);
            }
            match cmd.status() {
                Ok(st) if st.success() => {
                    if emit_c_path.is_none() {
                        let _ = std::fs::remove_file(&c_path);
                    }
                    println!("built {}", out_path);
                    ExitCode::SUCCESS
                }
                Ok(st) => {
                    eprintln!("error: `{}` failed with {}", cc, st);
                    ExitCode::from(1)
                }
                Err(e) => {
                    eprintln!("error: cannot run `{}`: {}", cc, e);
                    ExitCode::from(1)
                }
            }
        }
        "run" => {
            let no_check = flags.iter().any(|f| f == "--no-check");
            let stats = flags.iter().any(|f| f == "--stats");
            let opts = RunOptions { check_contracts: !no_check, ..RunOptions::default() };
            let start = Instant::now();
            // Big stack: the tree-walking interpreter recurses on Krait calls.
            let handle = std::thread::Builder::new()
                .stack_size(512 * 1024 * 1024)
                .spawn(move || {
                    let out = Box::new(std::io::BufWriter::new(std::io::stdout()));
                    let mut it = Interp::new(&program, &checked, opts, out);
                    let res = it.run_main();
                    it.flush();
                    (res, it.stats().clone())
                })
                .expect("spawn interpreter thread");
            match handle.join() {
                Ok((Ok(()), st)) => {
                    let elapsed = start.elapsed();
                    if stats {
                        eprintln!(
                            "stats: {} calls, {} contract checks, {:.3} ms",
                            st.function_calls,
                            st.contract_checks,
                            elapsed.as_secs_f64() * 1000.0
                        );
                    }
                    ExitCode::SUCCESS
                }
                Ok((Err(e), _)) => {
                    print_runtime_error(&file, &e);
                    ExitCode::from(2)
                }
                Err(_) => {
                    eprintln!("error: interpreter thread panicked");
                    ExitCode::from(3)
                }
            }
        }
        other => {
            eprintln!("error: unknown command `{}`\n\n{}", other, USAGE);
            ExitCode::from(2)
        }
    }
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let i = args.iter().position(|a| a == flag)?;
    args.get(i + 1).cloned()
}

fn print_runtime_error(file: &str, e: &RuntimeError) {
    let kind = match e.kind {
        ErrorKind::Type => "type",
        ErrorKind::Bounds => "bounds",
        ErrorKind::DivZero => "division by zero",
        ErrorKind::Overflow => "overflow",
        ErrorKind::Contract => "contract",
        ErrorKind::StackOverflow => "stack",
        ErrorKind::Unsupported => "unsupported",
    };
    eprintln!(
        "runtime error ({}) in `{}`: {}\n  --> {}:{}:{}",
        kind, e.fn_name, e.msg, file, e.span.line, e.span.col
    );
}

#[allow(dead_code)]
fn print_check_errors(file: &str, errs: &[CheckError]) {
    for e in errs {
        eprintln!("{}", render(&Diag { file: file.to_string(), line: e.span.line, col: e.span.col, msg: e.msg.clone() }));
    }
}
