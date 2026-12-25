//! Typed entry points between generated C and safe functions in a Cargo dependency.

use crate::ast::{Item, Program, Type};
use crate::codegen_c::mangle;
use std::collections::{BTreeMap, BTreeSet};

/// Modules may bind the same Rust item at different types (including a generic
/// function). Only declarations with the same path and ABI may share a symbol.
pub fn symbol(path: &str, params: &[(String, Type)], ret: &Type) -> String {
    let types: Vec<_> = params.iter().map(|(_, t)| t.to_string()).collect();
    format!("krait_rust_bind_{}", mangle(&format!("{}({})->{}", path, types.join(","), ret)))
}

pub fn source(program: &Program, imports: &BTreeSet<String>) -> String {
    let mut wrappers = BTreeMap::new();
    for item in &program.items {
        let Item::Fn(f) = item else { continue };
        let (Some(path), Some(symbol)) = (&f.rust_path, &f.c_symbol) else { continue };
        if !imports.contains(symbol) { continue; }
        wrappers.entry(symbol).or_insert_with(|| {
            let args: Vec<_> = (0..f.params.len()).map(|i| format!("a{i}")).collect();
            let params: Vec<_> = args.iter().zip(&f.params).map(|(a, (_, t))| format!("{a}: {t}")).collect();
            format!("#[unsafe(no_mangle)]\npub extern \"C\" fn {symbol}({}) -> {} {{ ::{path}({}) }}\n", params.join(", "), f.ret, args.join(", "))
        });
    }
    wrappers.into_values().collect()
}
