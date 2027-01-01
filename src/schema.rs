//! Versioned application records for JSON. Derivation writes ordinary source in the destination project.
mod emit;
use crate::toml::{self, Value};
use std::{collections::{BTreeMap, BTreeSet}, fs, io::Write, path::Path, process::ExitCode};

const USAGE: &str = "saanru schema generate SCHEMA.toml --out models.snru|models.py|models.mjs|models.rs\nsaanru schema check OLD.toml NEW.toml";

#[derive(Default)]
struct Schema {
    records: BTreeMap<String, BTreeMap<String, String>>,
    enums: BTreeMap<String, BTreeSet<String>>,
}

fn name(s: &str, ty: bool) -> bool {
    // Every spelling becomes a source identifier in Saanru, Python and Rust. Reserve names the emitters import,
    // and `mro`, which a dataclass takes for a default because every class of Python has it.
    const RESERVED: &str = "Self String Result Enum None True False TypeError ValueError Err Ok Some Option
        and as assert async await break class continue def del elif else except False finally for from global if import
        in is lambda mro nonlocal not or pass raise return True try while with yield
        abstract become box crate do dyn enum extern final fn gen impl let loop macro match mod move mut override
        priv pub ref self static struct super trait type typeof union unsafe unsized use virtual where yield";
    let mut bytes = s.bytes();
    bytes.next().is_some_and(|c| if ty { c.is_ascii_uppercase() } else { c.is_ascii_lowercase() })
        && bytes.all(|c| c.is_ascii_alphanumeric() || !ty && c == b'_')
        && !RESERVED.split_whitespace().any(|word| word == s) && crate::registry::is_module_name(s)
}

fn read(path: &Path) -> Result<Schema, String> {
    let source = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let doc = toml::parse(&source).map_err(|e| format!("{}:{}: {}", path.display(), e.line, e.msg))?;
    let fail = |line: usize, why: String| format!("{}:{line}: {why}", path.display());
    if doc.root.get("version").and_then(|e| e.value.text()) != Some("1") { return Err(fail(1, "expected schema version = 1".into())); }
    let mut schema = Schema::default();
    let mut names = BTreeSet::new();
    for section in doc.root.entries {
        let records = match section.key.as_str() {
            "version" => continue, "records" => true, "enums" => false,
            s => return Err(fail(section.line, format!("unknown schema section `{s}`"))),
        };
        let table = section.value.table().ok_or_else(|| fail(section.line, format!("expected [{}]", section.key)))?;
        for decl in &table.entries {
            let id = &decl.key;
            if !name(id, true) || !names.insert(id.clone()) { return Err(fail(decl.line, format!("invalid or duplicate type name `{id}`"))); }
            if records {
                let fields = decl.value.table().ok_or_else(|| fail(decl.line, format!("expected [records.{id}]")))?;
                let mut record = BTreeMap::new();
                for f in &fields.entries {
                    let ty = f.value.text().filter(|_| name(&f.key, false)).ok_or_else(|| fail(f.line, format!("invalid field `{id}.{}`", f.key)))?;
                    record.insert(f.key.clone(), ty.to_owned());
                }
                schema.records.insert(id.clone(), record);
            } else {
                let Value::List(v) = &decl.value else { return Err(fail(decl.line, format!("expected a list of variants for `{id}`"))); };
                let mut values = BTreeSet::new();
                for val in v {
                    let variant = val.text().filter(|n| name(n, true)).ok_or_else(|| fail(decl.line, format!("invalid variant of `{id}`")))?;
                    if !values.insert(variant.to_owned()) { return Err(fail(decl.line, format!("duplicate variant `{id}.{variant}`"))); }
                }
                if values.is_empty() { return Err(fail(decl.line, format!("empty enum `{id}`"))); }
                schema.enums.insert(id.clone(), values);
            }
        }
    }
    if schema.records.is_empty() { return Err(fail(1, "the schema needs a [records.Name] declaration".into())); }
    for (record, fields) in &schema.records {
        for (field, ty) in fields {
            if !matches!(ty.as_str(), "text" | "bool" | "i32") && !schema.enums.contains_key(ty) {
                return Err(format!("{}: unknown field type `{ty}` for `{record}.{field}`", path.display()));
            }
        }
    }
    Ok(schema)
}

fn generate(schema: &Schema, out: &Path) -> Result<(), String> {
    let ext = out.extension().and_then(|s| s.to_str()).unwrap_or("");
    let code = match ext {
        crate::loader::SOURCE_EXTENSION => emit::saanru(schema), "py" => emit::python(schema), "mjs" => emit::node(schema), "rs" => emit::rust(schema),
        _ => return Err("choose a .snru, .py, .mjs or .rs output".into()),
    };
    if ext == crate::loader::SOURCE_EXTENSION {
        let file = out.to_str().ok_or("expected a UTF-8 Saanru path")?;
        crate::analyze_inner(file, Some(&code), false).map_err(|errors| errors.into_iter()
            .map(|d| format!("{}:{}: {}", d.file, d.line, d.msg)).collect::<Vec<_>>().join("\n"))?;
    }
    let tmp = out.with_extension(format!("{ext}.{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new().create_new(true).write(true).open(&tmp)
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    let result = (|| {
        file.write_all(code.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, out)
    })();
    if result.is_err() { let _ = fs::remove_file(&tmp); }
    result.map_err(|e| format!("{}: {e}", out.display()))
}

fn check(old: &Schema, new: &Schema) -> Result<(), String> {
    let mut changes = Vec::new();
    for (name, fields) in &old.records {
        let Some(now) = new.records.get(name) else { changes.push(format!("removed record `{name}`")); continue };
        for field in fields.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
            if fields.get(field) != now.get(field) {
                changes.push(format!("`{name}.{field}`: {} -> {}", fields.get(field).map_or("absent", String::as_str), now.get(field).map_or("absent", String::as_str)));
            }
        }
    }
    for (name, variants) in &old.enums {
        if new.enums.get(name) != Some(variants) { changes.push(format!("changed or removed enum `{name}`")); }
    }
    if changes.is_empty() { Ok(()) } else { Err(changes.join("\n")) }
}

pub fn run(args: &[String]) -> ExitCode {
    if matches!(args, [s] if s == "--help" || s == "-h") { println!("{USAGE}"); return ExitCode::SUCCESS; }
    let result = match args {
        [cmd, old, new] if cmd == "check" => read(Path::new(old)).and_then(|o| check(&o, &read(Path::new(new))?)),
        [cmd, file, flag, out] if cmd == "generate" && flag == "--out" => read(Path::new(file)).and_then(|s| generate(&s, Path::new(out))),
        _ => Err(USAGE.into()),
    };
    match result { Ok(()) => ExitCode::SUCCESS, Err(msg) => crate::refuse(false, &msg) }
}
