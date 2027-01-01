//! A command module uses the WASI Preview 1 startup and I/O ABI provided by wasi-libc.
//! Named application imports use an independent module so hosts can supply them explicitly.

use crate::ast::{Item, Program};
use crate::flags::Line;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn imports(program: &Program, line: &Line) -> Result<Vec<String>, String> {
    for flag in ["--native", "--lib", "--parallel", "--gpu", "--link", "--static"] {
        if line.has(flag) { return Err(format!("`{flag}` is unavailable for a WASI command")); }
    }
    let mut imports = Vec::new();
    for name in line.values("--wasm-imports").flat_map(|s| s.split(',')) {
        // Import names are also written into C attributes. Accept only ordinary identifiers.
        let mut chars = name.bytes();
        if !chars.next().is_some_and(|c| c == b'_' || c.is_ascii_alphabetic()) ||
            !chars.all(|c| c == b'_' || c.is_ascii_alphanumeric()) ||
            !program.items.iter().any(|i| matches!(i, Item::Fn(f) if f.is_extern &&
                f.c_symbol.as_ref().unwrap_or(&f.name) == name && !crate::codegen_c::in_runtime(name))) {
            return Err(format!("unknown scalar extern for Wasm host import `{name}`"));
        }
        if !imports.iter().any(|n| n == name) { imports.push(name.to_owned()); }
    }
    // What the host gives is no function of the C library, whatever its name is.
    let from_c = program.items.iter().filter_map(|i| match i {
        Item::Fn(f) if f.is_extern => Some(f.c_symbol.as_ref().unwrap_or(&f.name)).filter(|n| !imports.contains(n)),
        _ => None,
    });
    match from_c.into_iter().find_map(|n| crate::libc::on_wasm(n)) {
        Some(why) => Err(why),
        None => Ok(imports),
    }
}

pub fn build(line: &Line, source: &str, output: &str, c: &str) -> Result<(), String> {
    // What of the runtime is in the program. Objects of JavaScript need tasks as well. These are
    // whole lines, or beginnings of them, which no text of the program can have in C.
    let parts = [("\nstatic const char saanru_py_help[]", "Python"), ("\nstatic void* saanru_js_help(", "JavaScript"), ("\nvoid* saanru_rust_alloc(", "Rust"),
        ("\nstatic saanru_string saanru_exec(", "`exec`"), ("\nstatic saanru_loop* saanru_loop_get(void)", "a task or a connection"), ("\n#define SAANRU_ATOMIC_RC 1\n", "a thread")];
    // A page keeps the stacks of tasks. No other host does.
    let web = line.value("--target") == Some("web");
    if let Some((_, what)) = parts.iter().find(|(part, what)| c.contains(part) && !(web && what.starts_with("a task"))) {
        return Err(format!("the program uses {what}, which is not available on {}", if web { "the web" } else { "wasm32-wasip1" }));
    }
    let out = Path::new(output);
    let scratch = crate::Scratch::beside(out, "wasi")?;
    let input = scratch.0.join("app.c");
    let module = scratch.0.join("app.wasm");
    let mut sources = std::collections::HashSet::new();
    sources.insert(fs::canonicalize(source).map_err(|e| e.to_string())?);
    sources.extend(crate::ast::module_files().iter().filter_map(|p| fs::canonicalize(p).ok()));
    let resolved = |p: &Path| -> Result<PathBuf, String> {
        if p.exists() { return fs::canonicalize(p).map_err(|e| e.to_string()); }
        let parent = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Ok(fs::canonicalize(parent).map_err(|e| e.to_string())?.join(p.file_name().ok_or("missing output filename")?))
    };
    let dest = resolved(out)?;
    if sources.contains(&dest) { return Err("output would replace the source file of a loaded module".into()); }
    if let Some(path) = line.value("--emit-c") {
        let path = Path::new(path);
        let file = resolved(path)?;
        if sources.contains(&file) || file == dest { return Err("use distinct paths for the source, generated C and Wasm output".into()); }
        fs::write(path, c).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    fs::write(&input, c).map_err(|e| e.to_string())?;
    let sdk = std::env::var_os("WASI_SDK_PATH").map(PathBuf::from);
    let cc = sdk.map(|s| s.join("bin").join(format!("clang{}", std::env::consts::EXE_SUFFIX)))
        .unwrap_or_else(|| PathBuf::from("wasm32-wasi-clang"));
    let command = || {
        let mut cmd = Command::new(&cc);
        cmd.args(["--target=wasm32-wasip1", "-Wno-deprecated-declarations", "-Wno-parentheses-equality"])
            .arg(format!("-O{}", line.value("--opt-level").unwrap_or("2")));
        cmd
    };
    let run = |cmd: &mut Command| -> Result<(), String> {
        let result = cmd.output().map_err(|e| format!("cannot run {}: {e}; set WASI_SDK_PATH to a WASI SDK installation", cc.display()))?;
        if result.status.success() { return Ok(()); }
        Err(format!("WASI compiler failed: {}", String::from_utf8_lossy(&result.stderr).trim_end()))
    };
    let more: Vec<&str> = line.value("--cc-flags").unwrap_or("").split_whitespace().collect();
    let mut cmd = command();
    let unwinds = web && c.contains(crate::cc::UNWINDS);
    if web {
        let assembly = scratch.0.join("app.s");
        let mut first = command();
        first.args(if unwinds { crate::cc::WEB_UNWINDING } else { &["-std=c11"] });
        if line.has("--no-check") { first.arg("-fwrapv"); }
        // Other files that somebody links are not for this step.
        first.args(more.iter().filter(|f| f.starts_with('-') || !Path::new(f).extension().is_some_and(|x| ["c", "o", "a", "s"].iter().any(|k| x == *k))));
        run(first.args(["-S", "-DSAANRU_WEB", "-D_WASI_EMULATED_GETPID", "-Wno-unused-command-line-argument"]).arg(&input).arg("-o").arg(&assembly))?;
        let text = fs::read_to_string(&assembly).map_err(|e| e.to_string())?;
        fs::write(&assembly, guarded(&text)).map_err(|e| e.to_string())?;
        // Nobody needs the names of functions, which take a third of the module.
        cmd.args(["-Wno-unused-command-line-argument", "-Wl,--strip-all,--compress-relocations"]).arg(&assembly);
        if unwinds { cmd.args(["-mexception-handling", "-mreference-types", "-mmultivalue", "-lsetjmp"]); }
    } else {
        cmd.arg("-std=c11");
        if line.has("--lto") { cmd.arg("-flto"); }
        if line.has("--no-check") { cmd.arg("-fwrapv"); }
        cmd.arg(&input);
    }
    cmd.args(["-D_WASI_EMULATED_GETPID", "-lwasi-emulated-getpid", "-lm"]);
    // As much as the first thread has elsewhere, instead of 64 KB. It comes before the data, so
    // that a program that needs more stops and does not write into them.
    cmd.args(["-Wl,-z,stack-size=8388608", "-Wl,--stack-first"]).args(&more).args(crate::objects::include_flags());
    run(cmd.arg("-o").arg(&module))?;
    fs::rename(&module, out).map_err(|e| format!("cannot write {}: {e}", out.display()))
}

/// The assembly of a program for a page, whose functions look whether what they take of the stack for C
/// is still there: see `WEB_STACK` in `codegen_c.rs`. LLVM has no option for that. A function that
/// calls no other one takes up to 128 bytes without a word, and those are left under the floor.
fn guarded(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut before: Vec<&str> = Vec::new(); // the instructions of this function so far
    for line in text.lines() {
        out.push_str(line);
        out.push('\n');
        let code = line.split('#').next().unwrap_or("").trim();
        if code.starts_with(".functype") { before.clear(); }
        if code.is_empty() || code.starts_with('.') || code.ends_with(':') { continue; }
        before.push(code);
        if !(code.starts_with("global.set") && code.ends_with("__stack_pointer")) { continue; }
        // How the new end of the stack was computed.
        let mut made = before.iter().rev().skip(1).filter(|c| !c.starts_with("local."));
        let small = match made.next().copied() {
            Some("i32.add") => continue, // gives back
            Some("i32.sub") => made.next().and_then(|c| c.strip_prefix("i32.const")).and_then(|n| n.trim().parse().ok()).is_some_and(|n: i64| (0..1 << 14).contains(&n)),
            _ => false,
        };
        // Less than the margin cannot have gone past the beginning of the memory. More can.
        out.push_str(if small {
            "\tglobal.get\t__stack_pointer\n\tglobal.get\tsaanru_web_floor\n\ti32.lt_u\n"
        } else {
            "\tglobal.get\t__stack_pointer\n\tglobal.get\tsaanru_web_floor\n\ti32.sub\n\tglobal.get\tsaanru_web_room\n\ti32.gt_u\n"
        });
        out.push_str("\tif\n\tcall\tsaanru_web_over\n\tunreachable\n\tend_if\n");
    }
    out
}
