//! Revision-bound edits of top-level function bodies. No user code runs here.
mod api;
use crate::{
    ast::{FnDecl, Item, Span},
    check::{self, ContractStatus},
    json_str as quote,
    lexer::{self, Tok, Token},
    loader::seen,
    parser::Parser,
    Policies,
};
use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    io::{self, Write},
    ops::Range,
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "saanru agent symbols FILE | symbol FILE NAME | edit FILE NAME --revision REV (--body '{ ... }' | --body-file PATH) [--dry-run | --apply] [--laws FILE --require NAMES] [check policies] [--json]
saanru agent api PACKAGE|FILE [--json] | api-diff BASELINE CANDIDATE [--deny-breaking] [--json]";
type Failure = (&'static str, String);
type Result<T> = std::result::Result<T, Failure>;

pub fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|s| matches!(s.as_str(), "-h" | "--help")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let result = match args.first().map(String::as_str) {
        Some("api" | "api-diff") => api::command(args),
        _ => execute(args).map(|receipt| (receipt, false)),
    };
    match result {
        Ok((receipt, rejected)) => {
            println!("{{\"version\":1,\"ok\":{},{receipt}}}", !rejected);
            if rejected { return ExitCode::FAILURE; }
            ExitCode::SUCCESS
        }
        Err((code, message)) => {
            println!(
                "{{\"version\":1,\"ok\":false,\"code\":{},\"message\":{}}}",
                quote(code),
                quote(&message)
            );
            ExitCode::FAILURE
        }
    }
}

fn io_error(e: io::Error) -> Failure {
    ("io", e.to_string())
}

fn stale() -> Failure {
    (
        "stale_revision",
        "inputs changed, query symbols again".into(),
    )
}

// Include the loader's search decisions (even absent files that could shadow
// another module). Check stamps around reads, but bind revisions to content.
fn revision(path: &Path, source: &str, inputs: &[(PathBuf, seen::Stamp)]) -> Result<String> {
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    source.hash(&mut h);
    for (p, stamp) in inputs {
        p.hash(&mut h);
        stamp.is_some().hash(&mut h);
        if stamp.is_some() {
            fs::read(p).map_err(io_error)?.hash(&mut h);
        }
        if seen::stamp(p) != *stamp {
            return Err(stale());
        }
    }
    Ok(format!("v1-{:016x}", h.finish()))
}

fn offset(src: &str, span: Span) -> Result<usize> {
    let at = crate::lexer::source_lines(src).nth(span.line - 1)
        .and_then(|(start, line)| line.char_indices().nth(span.col - 1).map(|(byte, _)| start + byte));
    at.ok_or_else(|| ("body", "cannot locate function body in the source".into()))
}

// The lexer skips comments and treats quoted braces as literal data.
fn body_range(src: &str, tokens: &[Token], span: Span) -> Result<Range<usize>> {
    let mut depth = 0;
    for t in tokens.iter().skip_while(|t| t.span != span) {
        match t.tok {
            Tok::LBrace => depth += 1,
            Tok::RBrace => {
                depth -= 1;
                if depth == 0 {
                    return Ok(offset(src, span)?..offset(src, t.span)? + 1);
                }
            }
            _ => {}
        }
    }
    Err(("body", "expected a complete block".into()))
}

fn parse(file: &str, src: &str) -> Result<Vec<(FnDecl, Range<usize>)>> {
    let tokens = lexer::lex(src).map_err(|errors| {
        for e in errors {
            crate::emit(true, file, e.span.line, e.span.col, "load", &e.msg);
        }
        ("parse", "invalid tokens".into())
    })?;
    let program = Parser::new(tokens.clone())
        .parse_program()
        .map_err(|errors| {
            for e in errors {
                crate::emit(true, file, e.span.line, e.span.col, "load", &e.msg);
            }
            ("parse", "invalid syntax".into())
        })?;
    let mut out = Vec::new();
    for item in program.items {
        if let Item::Fn(f) = item {
            if !f.is_extern {
                let range = body_range(src, &tokens, f.body.span)?;
                out.push((f, range));
            }
        }
    }
    Ok(out)
}

fn editable(path: &Path, f: &FnDecl) -> bool {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    !stem.eq_ignore_ascii_case("laws")
        && !stem.eq_ignore_ascii_case("proofs")
        && !f.name.starts_with("test_")
        && f.type_params.is_empty()
}

fn describe(
    path: &Path,
    src: &str,
    f: &FnDecl,
    range: &Range<usize>,
    analysis: Option<(&crate::Compiled, &crate::audit::Audit)>,
) -> String {
    use crate::lsp::Json as J;
    let params = f
        .params
        .iter()
        .map(|(n, t)| J::obj(vec![("name", J::str(n)), ("type", J::str(t.to_string()))]))
        .collect();
    let conditions = |es: &[crate::ast::Expr]| {
        J::Arr(es.iter().map(|e| J::str(check::expr_source(e))).collect())
    };
    let facts = analysis
        .filter(|_| f.type_params.is_empty())
        .map(|(c, a)| {
            let effects = a
                .effects
                .iter()
                .filter(|e| e.fn_name == f.name)
                .map(|e| e.effect)
                .collect::<std::collections::BTreeSet<_>>();
            let traps = a
                .traps
                .iter()
                .filter(|t| t.fn_name == f.name)
                .map(|t| {
                    J::obj(vec![
                        ("kind", J::str(&t.kind)),
                        ("line", J::Num(t.span.line as f64)),
                        ("col", J::Num(t.span.col as f64)),
                    ])
                })
                .collect();
            let reports = c
                .checked
                .reports
                .iter()
                .filter(|r| r.fn_name == f.name)
                .map(|r| {
                    let status = if r.kind == "requires" {
                        "assumed"
                    } else if r.status == ContractStatus::Proved {
                        "proved"
                    } else {
                        "runtime-checked"
                    };
                    J::obj(vec![
                        ("kind", J::str(r.kind)),
                        ("text", J::str(&r.text)),
                        ("status", J::str(status)),
                        ("rule", J::str(r.rule)),
                        ("line", J::Num(r.span.line as f64)),
                        ("col", J::Num(r.span.col as f64)),
                    ])
                })
                .collect();
            J::obj(vec![
                ("effects", J::Arr(effects.into_iter().map(J::str).collect())),
                ("traps", J::Arr(traps)),
                ("contracts", J::Arr(reports)),
            ])
        })
        .unwrap_or(J::Null);
    crate::lsp::to_string(&J::obj(vec![
        ("name", J::str(&f.name)),
        ("kind", J::str("function")),
        ("editable", J::Bool(editable(path, f))),
        ("line", J::Num(f.span.line as f64)),
        ("col", J::Num(f.span.col as f64)),
        ("params", J::Arr(params)),
        ("return_type", J::str(f.ret.to_string())),
        ("requires", conditions(&f.requires)),
        ("ensures", conditions(&f.ensures)),
        ("docs", J::Arr(f.doc.iter().map(J::str).collect())),
        ("body_start", J::Num(range.start as f64)),
        ("body_end", J::Num(range.end as f64)),
        ("body", J::str(&src[range.clone()])),
        ("analysis", facts),
    ]))
}

struct Edit<'a> {
    revision: &'a str,
    body: String,
    apply: bool,
    policies: Policies,
    laws: Option<(&'a str, &'a str)>,
}

fn options(args: &[String]) -> Result<Edit<'_>> {
    let mut rev = None;
    let mut body = None;
    let mut apply = None;
    let mut flags = Vec::new();
    let mut laws = None;
    let mut required = None;
    let mut it = args.iter();
    let usage = || ("usage", USAGE.into());
    while let Some(flag) = it.next() {
        let mut value = || it.next().ok_or_else(|| ("usage", format!("`{flag}` needs a value; usage: {USAGE}")));
        match flag.as_str() {
            "--laws" if laws.is_none() => laws = Some(value()?.as_str()),
            "--require" if required.is_none() => required = Some(value()?.as_str()),
            "--revision" if rev.is_none() => rev = Some(value()?.as_str()),
            "--body" | "--body-file" if body.is_none() => {
                let v = value()?;
                body = Some(if flag == "--body" {
                    v.clone()
                } else {
                    fs::read_to_string(v).map_err(io_error)?
                });
            }
            "--apply" | "--dry-run" if apply.is_none() => apply = Some(flag == "--apply"),
            "--require-contracts" | "--require-proved" | "--no-traps" | "--allow-effects"
                if !flags.contains(flag) =>
            {
                flags.push(flag.clone());
                if flag == "--allow-effects" {
                    flags.push(value()?.clone());
                }
            }
            "--json" => {}
            "--laws" | "--require" | "--revision" | "--body" | "--body-file" | "--apply" | "--dry-run" | "--require-contracts"
            | "--require-proved" | "--no-traps" | "--allow-effects" => {
                return Err(("usage", format!("`{flag}` was given before, or against another flag; usage: {USAGE}")))
            }
            _ => return Err(("usage", crate::flags::unknown_in(USAGE, flag))),
        }
    }
    // The policies are those of `saanru check`.
    let policies = crate::flags::read("check", &flags).and_then(|line| Policies::read(&line)).map_err(|m| ("usage", m))?;
    if laws.is_some() != required.is_some() {
        return Err(usage());
    }
    Ok(Edit {
        laws: laws.zip(required),
        revision: rev.ok_or_else(usage)?,
        body: body.ok_or_else(usage)?,
        apply: apply.unwrap_or(false),
        policies,
    })
}

fn execute(args: &[String]) -> Result<String> {
    let usage = || ("usage", USAGE.into());
    let [op, file, rest @ ..] = args else {
        return Err(usage());
    };
    let (name, edit) = match (op.as_str(), rest) {
        ("symbols", []) => (None, None),
        ("symbols", [j]) if j == "--json" => (None, None),
        ("symbol", [n]) => (Some(n), None),
        ("symbol", [n, j]) if j == "--json" => (Some(n), None),
        ("edit", [n, opts @ ..]) => (Some(n), Some(options(opts)?)),
        ("symbols" | "symbol", rest) => {
            let other = rest.iter().find(|a| a.starts_with('-') && *a != "--json");
            return Err(other.map_or_else(usage, |f| ("usage", crate::flags::unknown_in(USAGE, f))));
        }
        _ => return Err(usage()),
    };
    let path = Path::new(file);
    if path.extension().and_then(|s| s.to_str()) != Some("snru")
        || !fs::symlink_metadata(path).map_err(io_error)?.is_file()
    {
        return Err(("target", "expected a regular .snru file".into()));
    }
    let src = fs::read_to_string(path).map_err(io_error)?;
    seen::start();
    let baseline = crate::analyze_inner(file, Some(&src), false);
    let inputs = seen::take();
    let rev = revision(path, &src, &inputs)?;
    if edit.as_ref().is_some_and(|e| e.revision != rev) {
        return Err(stale());
    }
    let mut functions = parse(file, &src)?;
    if let Some(n) = name {
        functions.retain(|(f, _)| f.name == *n);
        if functions.len() != 1 {
            return Err((
                "symbol",
                format!("expected exactly one top-level function named {n}"),
            ));
        }
    }
    let header = format!("\"file\":{},\"revision\":{}", quote(file), quote(&rev));
    let Some(edit) = edit else {
        let audit = baseline
            .as_ref()
            .ok()
            .map(|c| crate::audit_program(file, &c.program, &c.checked, None))
            .transpose()
            .map_err(|m| ("audit", m))?;
        let analysis = baseline.as_ref().ok().zip(audit.as_ref());
        let symbols = functions
            .iter()
            .map(|(f, r)| describe(path, &src, f, r, analysis))
            .collect::<Vec<_>>()
            .join(",");
        if let Err(errors) = &baseline {
            diagnostics(errors);
        }
        return Ok(format!(
            "{header},\"checked\":{},\"symbols\":[{symbols}]",
            baseline.is_ok()
        ));
    };
    let (f, range) = &functions[0];
    if !editable(path, f) {
        return Err((
            "protected",
            "laws, proofs, tests and generic bodies cannot be edited".into(),
        ));
    }
    let body = edit.body.trim();
    if !body.starts_with('{') {
        let declaration = lexer::lex(body).ok().and_then(|t| Parser::new(t).parse_program().ok());
        if declaration.is_some_and(|p| matches!(&p.items[..], [Item::Fn(f)] if !f.is_extern)) {
            return Err(("body", "expected a braced function body; pass only `{ ... }` and omit the function signature".into()));
        }
    }
    let mut candidate = src.clone();
    candidate.replace_range(range.clone(), body);
    // Reparse in context. A valid program alone wouldn't rule out closing the
    // block early and injecting another declaration or commenting out tests.
    let parsed = parse(file, &candidate)?;
    if !parsed.iter().any(|(g, r)| {
        g.name == f.name && r.start == range.start && r.end == range.start + body.len()
    }) {
        return Err(("body", "replacement must be exactly one braced body".into()));
    }
    seen::start();
    let result = crate::analyze_inner(file, Some(&candidate), false);
    let after = seen::take();
    if after != inputs {
        return Err(stale());
    }
    let c = result.map_err(|errors| {
        diagnostics(&errors);
        ("check", "candidate rejected".into())
    })?;
    let audit = crate::audit_program(file, &c.program, &c.checked, None).map_err(|m| ("audit", m))?;
    if edit
        .policies
        .enforce(file, true, &c.program, &c.checked, Some(&audit))
        != 0
    {
        return Err(("policy", "candidate violates check policies".into()));
    }
    let next = revision(path, &candidate, &inputs)?;
    let mut law_inputs = Vec::new();
    if let Some((laws, required)) = edit.laws {
        let target = path.canonicalize().map_err(io_error)?;
        seen::start();
        let verdict = crate::laws::check_candidate(laws, required, &target, &f.name, &candidate);
        law_inputs = seen::take();
        verdict.map_err(|msg| ("law", msg))?;
    }
    let verify = || {
        if fs::read_to_string(path).map_err(io_error)? != src
            || law_inputs.iter().any(|(p, s)| seen::stamp(p) != *s)
            || revision(path, &src, &inputs)? != rev
        {
            return Err(stale());
        }
        Ok(())
    };
    let symbol = describe(
        path,
        &candidate,
        f,
        &(range.start..range.start + body.len()),
        Some((&c, &audit)),
    );
    if edit.apply && src != candidate {
        replace(path, &candidate, verify)?;
    } else {
        verify()?;
    }
    Ok(format!(
        "{header},\"candidate_revision\":{},\"applied\":{},\"changed\":{},\"symbol\":{symbol}",
        quote(&next),
        edit.apply,
        src != candidate
    ))
}

fn diagnostics(errors: &[crate::Diag]) {
    for e in errors {
        crate::emit(true, &e.file, e.line, e.col, e.phase, &e.msg);
    }
}

// A fixed exclusive sibling serializes cooperating writers through rename.
// Never remove a sibling we failed to create.
fn replace(path: &Path, text: &str, verify: impl FnOnce() -> Result<()>) -> Result<()> {
    let tmp = path.with_extension(format!("{}.agent-tmp", crate::loader::SOURCE_EXTENSION));
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(io_error)?;
    let result = (|| {
        let meta = fs::symlink_metadata(path).map_err(io_error)?;
        if !meta.is_file() || meta.permissions().readonly() {
            return Err(("target", "target must be writable and regular".into()));
        }
        out.set_permissions(meta.permissions()).map_err(io_error)?;
        out.write_all(text.as_bytes()).map_err(io_error)?;
        out.sync_all().map_err(io_error)?;
        drop(out);
        verify()?;
        fs::rename(&tmp, path).map_err(io_error)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
