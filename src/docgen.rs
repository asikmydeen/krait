//! `saanru doc`: render Markdown documentation from `///` and `//!` comments.
//!
//! One file per source file: module docs, then structs, enums, traits,
//! functions and impl blocks, each with its signature and documentation.

use crate::ast::*;

pub fn render(file: &str, program: &Program) -> String {
    let mut out = String::new();
    let title = std::path::Path::new(file)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "module".to_string());
    out.push_str(&format!("# {}\n\n", title));
    if !program.doc.is_empty() {
        for d in &program.doc {
            out.push_str(d);
            out.push('\n');
        }
        out.push('\n');
    }

    let mut structs: Vec<&StructDecl> = Vec::new();
    let mut enums: Vec<&EnumDecl> = Vec::new();
    let mut traits: Vec<&TraitDecl> = Vec::new();
    let mut fns: Vec<&FnDecl> = Vec::new();
    let mut impls: Vec<&Item> = Vec::new();
    let mut consts: Vec<&ConstDecl> = Vec::new();
    for item in &program.items {
        match item {
            Item::Struct(s) => structs.push(s),
            Item::Enum(e) => enums.push(e),
            Item::Trait(t) => traits.push(t),
            Item::Fn(f) => fns.push(f),
            Item::Impl { .. } => impls.push(item),
            Item::Const(c) => consts.push(c),
            _ => {}
        }
    }

    if !consts.is_empty() {
        out.push_str("## Constants\n\n");
        for c in consts {
            out.push_str(&format!(
                "### `const {}: {}`\n\n",
                c.name,
                c.ty
            ));
            docs(&c.doc, &mut out);
        }
    }

    if !structs.is_empty() {
        out.push_str("## Structs\n\n");
        for s in structs {
            let generics = shown_params(&s.type_params, &s.defaults, Type::to_string);
            let kind = match &s.opaque {
                Some(Opaque { rust: Some(_), .. }) => "extern rust type",
                Some(_) => "extern type",
                None if s.rust.is_some() => "extern rust struct",
                None if s.is_extern => "extern struct",
                None => "struct",
            };
            out.push_str(&format!("### `{} {}{}`\n\n", kind, s.name, generics));
            docs(&s.doc, &mut out);
            let fields: Vec<String> = s.fields.iter().map(|(n, t)| format!("`{}: {}`", n, t)).collect();
            if !fields.is_empty() {
                out.push_str(&format!("Fields: {}\n\n", fields.join(", ")));
            }
        }
    }

    if !enums.is_empty() {
        out.push_str("## Enums\n\n");
        for e in enums {
            let generics = shown_params(&e.type_params, &e.defaults, Type::to_string);
            let kind = if e.rust.is_some() { "extern rust enum" } else { "enum" };
            out.push_str(&format!("### `{} {}{}`\n\n", kind, e.name, generics));
            docs(&e.doc, &mut out);
            let variants: Vec<String> = e
                .variants
                .iter()
                .map(|(n, payload)| {
                    if payload.is_empty() {
                        format!("`{}`", n)
                    } else {
                        let ps: Vec<String> = payload.iter().map(|t| t.to_string()).collect();
                        format!("`{}({})`", n, ps.join(", "))
                    }
                })
                .collect();
            if !variants.is_empty() {
                out.push_str(&format!("Variants: {}\n\n", variants.join(", ")));
            }
        }
    }

    if !traits.is_empty() {
        out.push_str("## Traits\n\n");
        for t in traits {
            out.push_str(&format!("### `trait {}`\n\n", t.name));
            docs(&t.doc, &mut out);
            for m in &t.methods {
                let ps = params_sig(&m.params);
                let ret = if m.ret == Type::Unit { String::new() } else { format!(" -> {}", m.ret) };
                let default = if m.default.is_some() { " (has a default)" } else { "" };
                out.push_str(&format!("- `fn {}({}){}{}`\n", m.name, ps, ret, default));
            }
            if !t.methods.is_empty() {
                out.push('\n');
            }
        }
    }

    if !fns.is_empty() {
        out.push_str("## Functions\n\n");
        for f in fns {
            out.push_str(&format!("### `{}`\n\n", fn_sig(f)));
            docs(&f.doc, &mut out);
        }
    }

    if !impls.is_empty() {
        out.push_str("## Impl blocks\n\n");
        for item in impls {
            if let Item::Impl { trait_name, ty, methods, type_params, .. } = item {
                let generics = if type_params.is_empty() {
                    String::new()
                } else {
                    format!("<{}>", type_params.join(", "))
                };
                let head = match trait_name {
                    Some(t) => format!("impl{} {} for {}", generics, t, ty),
                    None => format!("impl{} {}", generics, ty),
                };
                out.push_str(&format!("### `{}`\n\n", head));
                for m in methods {
                    out.push_str(&format!("#### `{}`\n\n", fn_sig(m)));
                    docs(&m.doc, &mut out);
                }
            }
        }
    }

    out
}

fn docs(lines: &[String], out: &mut String) {
    if lines.is_empty() {
        return;
    }
    for l in lines {
        out.push_str(l);
        out.push('\n');
    }
    out.push('\n');
}

fn params_sig(params: &[(String, Type)]) -> String {
    params
        .iter()
        .enumerate()
        .map(|(i, (n, t))| {
            if n == "self" && i == 0 {
                match t {
                    Type::Ref(_, true) => "&mut self".to_string(),
                    Type::Ref(_, false) => "&self".to_string(),
                    _ => "self".to_string(),
                }
            } else {
                format!("{}: {}", n, t)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn fn_sig(f: &FnDecl) -> String {
    let mut s = format!("fn {}", f.name);
    if !f.type_params.is_empty() {
        let ps: Vec<String> = f
            .type_params
            .iter()
            .map(|(n, bounds)| {
                if bounds.is_empty() {
                    n.clone()
                } else {
                    format!("{}: {}", n, bounds.join(" + "))
                }
            })
            .collect();
        s.push_str(&format!("<{}>", ps.join(", ")));
    }
    s.push_str(&format!("({})", params_sig(&f.params)));
    let ret = match &f.ret {
        Type::App(_, ts) if f.is_async => &ts[0],
        t => t,
    };
    if *ret != Type::Unit {
        s.push_str(&format!(" -> {}", ret));
    }
    if f.is_async {
        s = format!("async {}", s);
    }
    if let Some(Foreign { lang, source, .. }) = &f.foreign {
        s = format!("extern {} {}", lang.word(), s);
        if let Source::Path(path) = source {
            s.push_str(&format!(" = {}", crate::parser::foreign_path(*lang, path)));
        }
    } else if f.is_extern {
        s = format!("extern {}", s);
    }
    s
}
