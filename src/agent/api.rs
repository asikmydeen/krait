//! Compare the named declarations of a Saanru package before monomorphization.
//! A saved manifest contains data only and can be compared without the old checkout.
use super::{diagnostics, io_error, stale, Result, USAGE};
use crate::{ast::*, loader, lsp::{self, Json as J}, registry};
use std::{collections::{BTreeMap, BTreeSet}, fs, path::{Path, PathBuf}};

const SCHEMA: &str = "saanru.source-api.v2";
const DECLARATIONS_ONLY: &str = "saanru.source-api.v1";

#[derive(Default)]
struct Api {
    symbols: BTreeMap<String, String>,
    contracts: BTreeMap<String, Vec<J>>,
    declarations_only: bool,
}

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
            let api = source_api(path)?;
            let symbols = api.symbols.into_iter().map(|(k, v)| (k, J::str(v))).collect();
            let contracts = api.contracts.into_iter().map(|(k, v)| (k, J::Arr(v))).collect();
            Ok((format!("\"schema\":{},\"symbols\":{},\"contracts\":{}", crate::json_str(SCHEMA),
                lsp::to_string(&J::Obj(symbols)), lsp::to_string(&J::Obj(contracts))), false))
        }
        [before, after] if diff => {
            let old = read(before)?;
            let new = read(after)?;
            let mut changes = Vec::new();
            let mut breaking = false;
            let covered = !old.declarations_only && !new.declarations_only;
            for key in old.symbols.keys().chain(new.symbols.keys()).collect::<BTreeSet<_>>() {
                let a = old.symbols.get(key);
                let b = new.symbols.get(key);
                let clauses = covered && old.contracts.get(key) != new.contracts.get(key);
                if a == b && !clauses { continue; }
                breaking |= a.is_some();
                let change = match (a, b) {
                    (None, _) => "added",
                    (_, None) => "removed",
                    _ => "changed",
                };
                let mut detail = vec![
                    ("symbol", J::str(key)), ("change", J::str(change)),
                    ("before", a.map_or(J::Null, J::str)), ("after", b.map_or(J::Null, J::str)),
                ];
                if clauses {
                    detail.push(("contracts_before", J::Arr(old.contracts.get(key).cloned().unwrap_or_default())));
                    detail.push(("contracts_after", J::Arr(new.contracts.get(key).cloned().unwrap_or_default())));
                }
                changes.push(J::obj(detail));
            }
            let denied = deny && (breaking || !covered);
            let code = if deny && breaking { "\"code\":\"breaking_api\",\"message\":\"public declarations changed\"," }
                else if denied { "\"code\":\"contract_coverage_unknown\",\"message\":\"regenerate v1 snapshots from their original sources to compare contracts\"," }
                else { "" };
            Ok((format!("{code}\"breaking\":{breaking},\"contracts_compared\":{covered},\"changes\":{}", lsp::to_string(&J::Arr(changes))), denied))
        }
        _ => Err(("usage", USAGE.into())),
    }
}

fn read(path: &Path) -> Result<Api> {
    if path.extension().and_then(|s| s.to_str()) != Some("json") || path.is_dir() { return source_api(path); }
    let invalid = || ("snapshot", format!("expected a source API snapshot from `saanru agent api`: {}", path.display()));
    let json = lsp::parse(&fs::read_to_string(path).map_err(io_error)?).ok_or_else(invalid)?;
    let schema = json.get("schema").and_then(J::as_str);
    if !matches!(schema, Some(SCHEMA | DECLARATIONS_ONLY)) || json.get("version") != Some(&J::Num(1.0))
        || json.get("ok") != Some(&J::Bool(true)) {
        return Err(invalid());
    }
    let Some(J::Obj(symbols)) = json.get("symbols") else { return Err(invalid()); };
    let mut api = Api::default();
    for (key, value) in symbols {
        let signature = value.as_str().ok_or_else(invalid)?;
        if key.is_empty() || signature.is_empty() || api.symbols.insert(key.clone(), signature.to_owned()).is_some() {
            return Err(invalid());
        }
    }
    api.declarations_only = schema == Some(DECLARATIONS_ONLY);
    if !api.declarations_only {
        let Some(J::Obj(contracts)) = json.get("contracts") else { return Err(invalid()); };
        for (key, value) in contracts {
            let J::Arr(clauses) = value else { return Err(invalid()); };
            if !api.symbols.contains_key(key) || clauses.is_empty() { return Err(invalid()); }
            let mut checked = Vec::new();
            for clause in clauses {
                let field = |k| clause.get(k).and_then(J::as_str).filter(|s| !s.is_empty()).ok_or_else(invalid);
                let kind = field("kind")?;
                let expression = field("expression")?;
                let hash = field("fingerprint")?;
                if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(invalid()); }
                checked.push(J::obj(vec![("kind", J::str(kind)), ("expression", J::str(expression)), ("fingerprint", J::str(hash))]));
            }
            if api.contracts.insert(key.clone(), checked).is_some() { return Err(invalid()); }
        }
    }
    Ok(api)
}

fn source_api(path: &Path) -> Result<Api> {
    let root = if path.is_dir() {
        // Published packages expose src/lib.snru even when the executable entry is elsewhere.
        if !path.join(crate::manifest::MANIFEST_FILE).is_file() { return Err(("target", format!("missing saanru.toml in {}", path.display()))); }
        path.join("src/lib.snru")
    } else {
        if path.extension().and_then(|s| s.to_str()) != Some(crate::loader::SOURCE_EXTENSION) { return Err(("target", "expected a package directory or .snru source".into())); }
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
    let mut api = Api::default();
    let result = collect(&root, &mut api);
    let resolved = loader::seen::take();
    result?;
    if original.iter().chain(&resolved).any(|(p, stamp)| loader::seen::stamp(p) != *stamp) { return Err(stale()); }
    Ok(api)
}

fn insert(api: &mut Api, key: String, value: String) -> Result<()> {
    if api.symbols.insert(key.clone(), value).is_some() {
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
    let package = &graph.packages[0];
    let exports = package.exports.as_ref().filter(|_| loader::library(&package.dir, &package.name)
        .and_then(|p| p.canonicalize().ok()).as_deref() == Some(root));
    let libraries = loader::std_files();
    let own: Vec<_> = module_files().iter().enumerate().map(|(i, p)| {
        let path = PathBuf::from(p);
        !libraries[i] && program.file_packages.get(&(i as u32)) == Some(&0) && path.canonicalize().is_ok_and(|p| p.starts_with(dir))
    }).collect();
    let local = |span: Span| span.file == 0 || own.get(span.file as usize) == Some(&true);
    let shown = exports.map(|names| reached(&program, names, &local));
    let exposed = |name: &str| shown.as_ref().is_none_or(|names| names.contains(name));
    let declared: BTreeSet<String> = program.items.iter().filter_map(|item| match item {
        Item::Struct(s) if local(s.span) => Some(s.name.clone()),
        Item::Enum(e) if local(e.span) => Some(e.name.clone()),
        _ => None,
    }).collect();
    for item in program.items {
        match item {
            Item::Fn(f) if local(f.span) && exposed(&f.name) && (exports.is_some() || f.name != "main" && public_fn(&f.name)) => {
                let key = format!("fn {}", f.name);
                add_contracts(api, &key, &f);
                insert(api, key, signature(&f))?;
            }
            Item::Const(c) if local(c.span) && exposed(&c.name) => {
                insert(api, format!("const {}", c.name), c.ty.to_string())?;
            }
            Item::Struct(s) if local(s.span) && exposed(&s.name) => {
                let kind = if s.opaque.is_some() { "opaque" } else if s.is_extern { "extern struct" } else { "struct" };
                let generics = shown_params(&s.type_params, &s.defaults, |t| t.to_string());
                let fields = s.fields.iter().map(|(n, t)| format!("{n}: {t}")).collect::<Vec<_>>().join(", ");
                insert(api, format!("type {}", s.name), format!("{kind}{generics} {{ {fields} }}"))?;
            }
            Item::Enum(e) if local(e.span) && exposed(&e.name) => {
                let generics = shown_params(&e.type_params, &e.defaults, |t| t.to_string());
                let variants = e.variants.iter().map(|(n, ts)| format!("{n}({})", types(ts))).collect::<Vec<_>>().join(", ");
                insert(api, format!("type {}", e.name), format!("enum{generics} {{ {variants} }}"))?;
            }
            Item::Trait(t) if local(t.span) && exposed(&t.name) => {
                let mut methods = t.methods.iter().map(|m| {
                    let args = parameters(&m.params);
                    let default = if m.default.is_some() { " default" } else { "" };
                    format!("{}({args}) -> {}{default}", m.name, m.ret)
                }).collect::<Vec<_>>();
                methods.sort();
                insert(api, format!("trait {}", t.name), format!("trait {{ {} }}", methods.join(", ")))?;
            }
            Item::Impl { trait_name, ty, methods, type_params, span } if local(span) => {
                // Nobody gets a value of a type of the package that no export leads to, whatever traits it has.
                let seen = match &ty {
                    Type::Named(n) | Type::App(n, _) if exposed(n) || declared.contains(n) => exposed(n),
                    _ => trait_name.as_deref().is_some_and(exposed),
                };
                if exports.is_some() && !seen { continue; }
                let generics = shown_params(&type_params, &[], |t| t.to_string());
                let owner = match trait_name {
                    Some(tr) => {
                        insert(api, format!("impl {tr} for {ty}"), format!("impl{generics} {tr} for {ty}"))?;
                        format!("{tr} for {ty}")
                    }
                    None => ty.to_string(),
                };
                for f in methods.iter().filter(|f| public_fn(&f.name)) {
                    let key = format!("method {owner}::{}", f.name);
                    add_contracts(api, &key, f);
                    insert(api, key, format!("impl{generics} {}", signature(f)))?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The declarations that an export list leads to. Who uses the package gets values of types that
/// the list leaves out too, and with them their fields, variants and methods.
fn reached(program: &Program, exports: &BTreeSet<String>, local: &dyn Fn(Span) -> bool) -> BTreeSet<String> {
    fn names(ty: &Type, out: &mut BTreeSet<String>) {
        match ty {
            Type::Named(n) | Type::Dyn(n) => { out.insert(n.clone()); }
            Type::App(n, args) => { out.insert(n.clone()); args.iter().for_each(|t| names(t, out)); }
            Type::Tuple(ts) => ts.iter().for_each(|t| names(t, out)),
            Type::Array(t, _) | Type::Ref(t, _) => names(t, out),
            Type::Fn(ts, ret) => { ts.iter().for_each(|t| names(t, out)); names(ret, out); }
            _ => {}
        }
    }
    fn function(f: &FnDecl, out: &mut BTreeSet<String>) {
        out.extend(f.type_params.iter().flat_map(|(_, bounds)| bounds.iter().cloned()));
        f.params.iter().for_each(|(_, t)| names(t, out));
        names(&f.ret, out);
    }
    // A name that something else has at the top is `self::name`.
    let listed = |name: &&String| exports.contains(name.strip_prefix("self::").unwrap_or(name));
    let mut shown: BTreeSet<String> = program.items.iter().filter_map(|item| match item {
        Item::Fn(f) => Some(&f.name),
        Item::Const(c) => Some(&c.name),
        Item::Struct(s) => Some(&s.name),
        Item::Enum(e) => Some(&e.name),
        Item::Trait(t) => Some(&t.name),
        _ => None,
    }).filter(listed).cloned().collect();
    loop {
        let before = shown.len();
        for item in &program.items {
            match item {
                Item::Fn(f) if local(f.span) && shown.contains(&f.name) => function(f, &mut shown),
                Item::Const(c) if local(c.span) && shown.contains(&c.name) => names(&c.ty, &mut shown),
                Item::Struct(s) if local(s.span) && shown.contains(&s.name) => {
                    s.defaults.iter().chain(s.fields.iter().map(|(_, t)| t)).for_each(|t| names(t, &mut shown));
                }
                Item::Enum(e) if local(e.span) && shown.contains(&e.name) => {
                    e.defaults.iter().chain(e.variants.iter().flat_map(|(_, ts)| ts)).for_each(|t| names(t, &mut shown));
                }
                Item::Trait(t) if local(t.span) && shown.contains(&t.name) => for m in &t.methods {
                    m.params.iter().for_each(|(_, t)| names(t, &mut shown));
                    names(&m.ret, &mut shown);
                },
                Item::Impl { trait_name, ty: Type::Named(n) | Type::App(n, _), methods, span, .. } if local(*span) && shown.contains(n) => {
                    shown.extend(trait_name.clone());
                    methods.iter().filter(|f| public_fn(&f.name)).for_each(|f| function(f, &mut shown));
                }
                _ => {}
            }
        }
        if shown.len() == before { return shown; }
    }
}

/// Each clause carries its readable condition and the identity of the complete resolved expression.
/// The diagnostic renderer abbreviates closures and statement blocks, so its text alone cannot gate changes.
fn add_contracts(api: &mut Api, symbol: &str, f: &FnDecl) {
    let mut clauses = Vec::new();
    let mut record = |kind: String, condition: &Expr| {
        let mut e = condition.clone();
        let params: Vec<_> = f.params.iter().map(|(name, _)| name.as_str()).collect();
        let nested = has_block(&e);
        if !nested { positional(&mut e, &params); }
        let text = crate::check::expr_source(&e);
        erase_places(&mut e);
        // Nested binders can shadow a parameter. Preserve their names and the parameter binding order.
        let bindings = if nested { params.as_slice() } else { &[] };
        let fingerprint = crate::lock::sha256(format!("{bindings:?} {e:?}").as_bytes());
        clauses.push(J::obj(vec![("kind", J::str(kind)), ("expression", J::str(text)), ("fingerprint", J::str(fingerprint))]));
    };
    for (i, c) in f.requires.iter().enumerate() {
        record(f.refined_params.get(i).map_or_else(|| "requires".into(), |n| format!("where parameter {}", n + 1)), c);
    }
    for (i, c) in f.ensures.iter().enumerate() {
        record(if i == 0 && f.refined_result { "where result" } else { "ensures" }.into(), c);
    }
    for c in &f.decreases { record("decreases".into(), c); }
    if !clauses.is_empty() { api.contracts.insert(symbol.to_owned(), clauses); }
}

fn has_block(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Value(_) | ExprKind::Closure(_)) || e.children().into_iter().any(has_block)
}

fn positional(e: &mut Expr, params: &[&str]) {
    if let ExprKind::Var(name) | ExprKind::Call(name, _) = &mut e.kind {
        if let Some(i) = params.iter().position(|p| p == name) { *name = format!("${}", i + 1); }
    }
    for child in e.children_mut() { positional(child, params); }
}

fn erase_places(e: &mut Expr) {
    e.span = Span::default();
    match &mut e.kind {
        ExprKind::Closure(c) => { c.span = Span::default(); erase_block(&mut c.body); }
        ExprKind::Value(b) => erase_block(b),
        ExprKind::Ui(ui) => match &mut **ui {
            Ui::Nodes(b) => erase_block(b),
            Ui::Rows(r) => {
                erase_places(&mut r.over);
                r.end.iter_mut().for_each(|(e, _)| erase_places(e));
                r.key.iter_mut().for_each(erase_places);
                erase_block(&mut r.body);
            }
        },
        _ => for child in e.children_mut() { erase_places(child); },
    }
}

fn erase_block(b: &mut Block) {
    fn pattern(p: &mut Pattern) {
        match p {
            Pattern::Lit(e) => erase_places(e),
            Pattern::Range { low, high, .. } => low.iter_mut().chain(high).for_each(erase_places),
            Pattern::Name(_, p) => p.iter_mut().for_each(|p| pattern(p)),
            Pattern::Or(ps) | Pattern::Tuple(ps) | Pattern::Variant { parts: ps, .. } => ps.iter_mut().for_each(pattern),
            Pattern::Struct { fields, .. } => fields.iter_mut().for_each(|(_, p)| pattern(p)),
            Pattern::Wildcard => {}
        }
    }
    b.span = Span::default();
    for s in &mut b.stmts {
        s.span = Span::default();
        match &mut s.kind {
            StmtKind::Let { init, .. } | StmtKind::Expr(init) | StmtKind::Give(init) | StmtKind::Guard(init) => erase_places(init),
            StmtKind::Assign { target, value } => { erase_places(target); erase_places(value); }
            StmtKind::Return(v) => v.iter_mut().for_each(erase_places),
            StmtKind::If { cond, then_block, else_block } => {
                erase_places(cond); erase_block(then_block); else_block.iter_mut().for_each(erase_block);
            }
            StmtKind::While { cond, invariants, decreases, body } => {
                erase_places(cond); invariants.iter_mut().chain(decreases).for_each(erase_places); erase_block(body);
            }
            StmtKind::Match { scrutinee, arms } => {
                erase_places(scrutinee);
                for arm in arms { arm.span = Span::default(); pattern(&mut arm.pattern); erase_block(&mut arm.body); }
            }
            StmtKind::Block(inner) => erase_block(inner),
            StmtKind::Break | StmtKind::Continue => {}
        }
    }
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
