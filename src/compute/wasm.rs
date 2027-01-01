//! Link the compute core's scalar C function as a freestanding WebAssembly export.
use super::{invoke, params, Core};
use std::{env, fs, path::Path, process::Command};

pub(super) fn build(core: &Core, zip: bool, buffer: bool, dir: &Path) -> Result<(), String> {
    let mut source = format!("unsigned int saanru_scalar({}) {{\n{}}}\n", params(zip), core.body());
    if buffer {
        // wasm-ld places __heap_base after static data and the stack. All lanes live
        // above it. The module has no imports or callbacks during a batch.
        source.push_str("extern unsigned char __heap_base;\n");
        source.push_str("unsigned saanru_buffer_base(void) { return (unsigned)&__heap_base; }\n");
        source.push_str("unsigned saanru_batch(unsigned count) {\n");
        source.push_str("    unsigned base = saanru_buffer_base();\n");
        source.push_str("    unsigned long long end = (unsigned long long)__builtin_wasm_memory_size(0) << 16;\n");
        let width = if zip { 8 } else { 4 };
        source.push_str(&format!("    if ((unsigned long long)count * {width} + base > end) return 0;\n"));
        source.push_str("    unsigned *lanes = (unsigned *)base;\n");
        let call = if zip { "saanru_scalar(lanes[2*i], lanes[2*i+1])" } else { "saanru_scalar(lanes[i])" };
        source.push_str(&format!("    for (unsigned i=0; i<count; ++i) lanes[i] = {call};\n    return 1;\n}}\n"));
    }
    let input = dir.join("scalar.c");
    let object = dir.join("scalar.o");
    fs::write(&input, source).map_err(|e| e.to_string())?;

    let cc = env::var_os("SAANRU_WASM_CC").unwrap_or_else(|| "clang".into());
    invoke(Command::new(cc).args(["--target=wasm32-unknown-unknown", "-std=c11", "-O2",
        "-ffreestanding", "-fno-stack-protector", "-c"]).arg(input).arg("-o").arg(&object))
        .map_err(|e| format!("{e}; use a clang with the wasm32 target or set SAANRU_WASM_CC"))?;

    let ld = env::var_os("SAANRU_WASM_LD").unwrap_or_else(|| "wasm-ld".into());
    let mut link = Command::new(ld);
    link.args(["--no-entry", "--export=saanru_scalar", "--strip-all"]);
    if buffer { link.args(["--export-memory", "--export=saanru_buffer_base", "--export=saanru_batch"]); }
    invoke(link.arg(object).arg("-o").arg(dir.join("product")))
        .map_err(|e| format!("{e}; install wasm-ld or set SAANRU_WASM_LD to its path"))
}
