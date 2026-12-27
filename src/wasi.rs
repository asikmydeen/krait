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
    let parts = [("\nstatic const char krait_py_help[]", "Python"), ("\nstatic void* krait_js_help(", "JavaScript"), ("\nvoid* krait_rust_alloc(", "Rust"),
        ("\nstatic krait_string krait_exec(", "`exec`"), ("\nstatic krait_loop* krait_loop_get(void)", "a task or a connection"), ("\n#define KRAIT_ATOMIC_RC 1\n", "a thread")];
    if let Some((_, what)) = parts.iter().find(|(part, _)| c.contains(part)) {
        return Err(format!("the program uses {what}, which is not available on wasm32-wasip1"));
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
    let mut cmd = Command::new(&cc);
    cmd.args(["--target=wasm32-wasip1", "-std=c11", "-Wno-deprecated-declarations", "-Wno-parentheses-equality"])
        .arg(format!("-O{}", line.value("--opt-level").unwrap_or("2")));
    if line.has("--lto") { cmd.arg("-flto"); }
    if line.has("--no-check") { cmd.arg("-fwrapv"); }
    cmd.arg(&input).args(["-D_WASI_EMULATED_GETPID", "-lwasi-emulated-getpid", "-lm"]);
    // As much as the first thread has elsewhere, instead of 64 KB. It comes before the data, so
    // that a program that needs more stops and does not write into them.
    cmd.args(["-Wl,-z,stack-size=8388608", "-Wl,--stack-first"]);
    cmd.args(line.value("--cc-flags").unwrap_or("").split_whitespace());
    let result = cmd.arg("-o").arg(&module).output().map_err(|e| format!("cannot run {}: {e}; set WASI_SDK_PATH to a WASI SDK installation", cc.display()))?;
    if !result.status.success() {
        return Err(format!("WASI compiler failed: {}", String::from_utf8_lossy(&result.stderr).trim_end()));
    }
    fs::rename(&module, out).map_err(|e| format!("cannot write {}: {e}", out.display()))
}
