//! Compare the named declarations of a Krait package before monomorphization.
//! A saved manifest contains data only and can be compared without the old checkout.
use super::{diagnostics, io_error, stale, Result, USAGE};
use crate::{ast::*, loader, lsp::{self, Json as J}, registry};
use std::{collections::{BTreeMap, BTreeSet}, fs, path::{Path, PathBuf}};

const SCHEMA: &str = "krait.source-api.v1";
type Api = BTreeMap<String, String>;

pub(super) fn command(args: &[String]) -> Result<(String, bool)> {
    let mut paths = Vec::new();
    let diff = args[0] == "api-diff";
    let mut deny = false;
    for arg in &args[1..] {
        match arg.as_str() {
            "--json" => {}
            "--deny-breaking" if diff && !deny => deny = true,
            s if !s.starts_with('-') => paths.push(Path::new(s)),
            _ => return Err(("usage", USAGE.into())),
        }
    }
    match paths.as_slice() {
        [path] if !diff => {
            let symbols = source_api(path)?.into_iter().map(|(k, v)| (k, J::str(v))).collect();
            Ok((format!("\"schema\":{},\"symbols\":{}", crate::json_str(SCHEMA), lsp::to_string(&J::Obj(symbols))), false))
        }
        [before, after] if diff => {
            let old = read(before)?;
            let new = read(after)?;
            let mut changes = Vec::new();
            let mut breaking = false;
            for key in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
                let a = old.get(key);
                let b = new.get(key);
                if a == b { continue; }
                breaking |= a.is_some();
                let change = match (a, b) {
                    (None, _) => "added",
                    (_, None) => "removed",
                    _ => "changed",
                };
                changes.push(J::obj(vec![
                    ("symbol", J::str(key)), ("change", J::str(change)),
                    ("before", a.map_or(J::Null, J::str)), ("after", b.map_or(J::Null, J::str)),
                ]));
            }
            let denied = deny && breaking;
            let code = if denied { "\"code\":\"breaking_api\",\"message\":\"public declarations changed\"," } else { "" };
            Ok((format!("{code}\"breaking\":{breaking},\"changes\":{}", lsp::to_string(&J::Arr(changes))), denied))
        }
        _ => Err(("usage", USAGE.into())),
    }
}

fn read(path: &Path) -> Result<Api> {
    if path.extension().and_then(|s| s.to_str()) != Some("json") || path.is_dir() { return source_api(path); }
    let invalid = || ("snapshot", format!("expected a {} snapshot from `krait agent api`: {}", SCHEMA, path.display()));
    let json = lsp::parse(&fs::read_to_string(path).map_err(io_error)?).ok_or_else(invalid)?;
    if json.get("schema").and_then(J::as_str) != Some(SCHEMA) || json.get("version") != Some(&J::Num(1.0))
        || json.get("ok") != Some(&J::Bool(true)) {
        return Err(invalid());
    }
    let Some(J::Obj(symbols)) = json.get("symbols") else { return Err(invalid()); };
    let mut api = Api::new();
    for (key, value) in symbols {
        let signature = value.as_str().ok_or_else(invalid)?;
        if key.is_empty() || signature.is_empty() || api.insert(key.clone(), signature.to_owned()).is_some() {
            return Err(invalid());
        }
    }
    Ok(api)
}

fn source_api(path: &Path) -> Result<Api> {
    let root = if path.is_dir() {
        // Published packages expose src/lib.kr even when the executable entry is elsewhere.
        if !path.join("krait.toml").is_file() { return Err(("target", format!("missing krait.toml in {}", path.display()))); }
        path.join("src/lib.kr")
    } else {
        if path.extension().and_then(|s| s.to_str()) != Some("kr") { return Err(("target", "expected a package directory or .kr source".into())); }
        path.to_owned()
    };
    let root = root.canonicalize().map_err(io_error)?;
    let file = root.to_str().ok_or(("target", "expected a UTF-8 source path".into()))?;
    // Observe the checked load as well as the resolved declaration load. The latter
    // preserves generic definitions and methods that the checked tree specializes.
    loader::seen::start();
    let checked = crate::analyze_inner(file, None, false);
    let original = loader::seen::take();
    checked.map_err(|errors| { diagnostics(&errors); ("check", format!("cannot compare an unchecked source: {file}")) })?;
    loader::seen::start();
    let mut api = Api::new();
    let result = collect(&root, &mut api);
    let resolved = loader::seen::take();
    result?;
    if original.iter().chain(&resolved).any(|(p, stamp)| loader::seen::stamp(p) != *stamp) { return Err(stale()); }
    Ok(api)
}

fn insert(api: &mut Api, key: String, value: String) -> Result<()> {
    if api.insert(key.clone(), value).is_some() {
        return Err(("api", format!("ambiguous API symbol: {key}")));
    }
    Ok(())
}

fn collect(root: &Path, api: &mut Api) -> Result<()> {
    let graph = registry::graph::of(root).map_err(|e| ("load", e.msg))?;
    let program = loader::load(root, None, &graph, None).map_err(|errors| {
        ("load", errors.into_iter().map(|e| format!("{}:{}: {}", e.file, e.line, e.msg)).collect::<Vec<_>>().join("\n"))
    })?;
    let dir = root.parent().ok_or(("target", "expected a source directory".into()))?;
    let dependencies: Vec<_> = graph.packages.iter().skip(1).filter_map(|p| p.dir.canonicalize().ok()).collect();
    let libraries = loader::std_files();
    let own: Vec<_> = module_files().iter().enumerate().map(|(i, p)| {
        let path = PathBuf::from(p);
        !libraries[i] && path.canonicalize().is_ok_and(|p| p.starts_with(dir)
            && !dependencies.iter().any(|d| p.starts_with(d)))
    }).collect();
    let local = |span: Span| span.file == 0 || own.get(span.file as usize) == Some(&true);
    for item in program.items {
        match item {
            Item::Fn(f) if local(f.span) && f.name != "main" && public_fn(&f.name) => {
                insert(api, format!("fn {}", f.name), signature(&f))?;
            }
            Item::Const(c) if local(c.span) => {
                insert(api, format!("const {}", c.name), c.ty.to_string())?;
            }
            Item::Struct(s) if local(s.span) => {
                let kind = if s.opaque.is_some() { "opaque" } else if s.is_extern { "extern struct" } else { "struct" };
                let generics = shown_params(&s.type_params, &s.defaults, |t| t.to_string());
                let fields = s.fields.iter().map(|(n, t)| format!("{n}: {t}")).collect::<Vec<_>>().join(", ");
                insert(api, format!("type {}", s.name), format!("{kind}{generics} {{ {fields} }}"))?;
            }
            Item::Enum(e) if local(e.span) => {
                let generics = shown_params(&e.type_params, &e.defaults, |t| t.to_string());
                let variants = e.variants.iter().map(|(n, ts)| format!("{n}({})", types(ts))).collect::<Vec<_>>().join(", ");
                insert(api, format!("type {}", e.name), format!("enum{generics} {{ {variants} }}"))?;
            }
            Item::Trait(t) if local(t.span) => {
                let mut methods = t.methods.iter().map(|m| {
                    let args = parameters(&m.params);
                    let default = if m.default.is_some() { " default" } else { "" };
                    format!("{}({args}) -> {}{default}", m.name, m.ret)
                }).collect::<Vec<_>>();
                methods.sort();
                insert(api, format!("trait {}", t.name), format!("trait {{ {} }}", methods.join(", ")))?;
            }
            Item::Impl { trait_name, ty, methods, type_params, span } if local(span) => {
                let generics = shown_params(&type_params, &[], |t| t.to_string());
                let owner = match trait_name {
                    Some(tr) => {
                        insert(api, format!("impl {tr} for {ty}"), format!("impl{generics} {tr} for {ty}"))?;
                        format!("{tr} for {ty}")
                    }
                    None => ty.to_string(),
                };
                for f in methods.iter().filter(|f| public_fn(&f.name)) {
                    insert(api, format!("method {owner}::{}", f.name), format!("impl{generics} {}", signature(f)))?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn public_fn(name: &str) -> bool {
    !name.ends_with(loader::WAITS) && !name.rsplit("::").next().is_some_and(|n| n.starts_with("test_"))
}

fn types(ts: &[Type]) -> String {
    ts.iter().map(Type::to_string).collect::<Vec<_>>().join(", ")
}

fn parameters(params: &[(String, Type)]) -> String {
    params.iter().map(|(name, ty)| {
        if name == "self" { format!("self: {ty}") } else { ty.to_string() }
    }).collect::<Vec<_>>().join(", ")
}

fn signature(f: &FnDecl) -> String {
    let bounds = f.type_params.iter().map(|(name, bs)| {
        if bs.is_empty() { name.clone() } else { format!("{name}: {}", bs.join(" + ")) }
    }).collect::<Vec<_>>();
    let generics = if bounds.is_empty() { String::new() } else { format!("<{}>", bounds.join(", ")) };
    let params = parameters(&f.params);
    let mode = if f.is_async { "async " } else { "" };
    format!("{mode}fn{generics}({params}) -> {}", f.ret)
}
