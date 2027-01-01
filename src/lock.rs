//! Offline input inventory. Verification regenerates canonical JSON without
//! interpreting paths or commands from the lock.
use crate::{ast, json_str as q, loader, manifest};
use std::{
    collections::BTreeSet,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "saanru lock [file.snru | directory] [--verify] [--json] [--out FILE]
  [--target TARGET] [--link LIB] [--cc-flags FLAGS] [--native FILE]
  [--adapter KIND=FILE] [--tool NAME=FILE]";
const PREFIX: &str = "{\n  \"schema\":\"saanru.lock.v1\",\n";

pub fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|s| matches!(s.as_str(), "-h" | "--help")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let json = args.iter().any(|s| s == "--json");
    match execute(args) {
        Ok((action, path, body)) => {
            if json {
                println!(
                    r#"{{"ok":true,"action":"{action}","path":{},"manifest":{}}}"#,
                    q(&path.display().to_string()),
                    body.trim_end()
                );
            } else {
                println!("{action} {}", path.display());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            if json {
                println!(r#"{{"ok":false,"error":{}}}"#, q(&e));
            } else {
                eprintln!("error: {e}");
            }
            ExitCode::FAILURE
        }
    }
}

fn execute(args: &[String]) -> Result<(&'static str, PathBuf, String), String> {
    let mut input = None;
    let mut output = None;
    let mut verify = false;
    let mut links = Vec::new();
    let mut files = Vec::new();
    let host = format!(
        "{}-{}-{}",
        env::consts::ARCH,
        env::consts::OS,
        if cfg!(target_env = "musl") {
            "musl"
        } else if cfg!(target_env = "gnu") {
            "gnu"
        } else {
            "default"
        }
    );
    let mut target = host.as_str();
    let mut flags = "";
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .filter(|v| !v.is_empty() && !v.starts_with("--"))
                .ok_or_else(|| format!("`{arg}` needs a value; usage: {USAGE}"))
        };
        match arg.as_str() {
            "--verify" | "--check" => verify = true,
            "--json" | "--offline" => (),
            "--out" | "-o" => output = Some(PathBuf::from(value()?)),
            "--link" => links.push(value()?.clone()),
            "--cc-flags" => flags = value()?,
            "--target" => target = value()?,
            "--native" => files.push(("native", "", PathBuf::from(value()?))),
            "--adapter" | "--tool" => {
                let (name, file) = value()?
                    .split_once('=')
                    .filter(|(k, v)| !k.is_empty() && !v.is_empty())
                    .ok_or_else(|| format!("expected {arg} NAME=FILE"))?;
                files.push((&arg[2..], name, PathBuf::from(file)));
            }
            _ if !arg.starts_with('-') && input.is_none() => input = Some(PathBuf::from(arg)),
            _ if arg.starts_with('-') => return Err(crate::flags::unknown_in(USAGE, arg)),
            _ => return Err(format!("unexpected argument {arg}\n{USAGE}")),
        }
    }
    let start = input.unwrap_or_else(|| PathBuf::from("."));
    let package = manifest::find(&start);
    // Preserve loader order so swapping two symlink targets changes the lock.
    let mut sources = Vec::new();
    let root;
    let base;
    let mut identity = "null".to_string();
    if let Some(path) = package {
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let m = manifest::parse_own(&text, &path).map_err(|e| e.to_string())?;
        root = if start.is_dir() || start.file_name() == path.file_name() {
            m.entry_path()
        } else {
            start
        };
        base = canonical(&m.dir)?;
        identity = format!(
            r#"{{"name":{},"version":{},"path":"saanru.toml","sha256":"{}"}}"#,
            q(m.name.as_deref().unwrap_or("unnamed")),
            q(m.version.as_deref().unwrap_or("0.0.0")),
            sha256(text.as_bytes())
        );
    } else {
        if start.is_dir() {
            return Err("no saanru.toml found, supply a .snru entry".into());
        }
        base = canonical(&start)?
            .parent()
            .ok_or("missing parent")?
            .to_owned();
        root = start;
    }
    let path = output.unwrap_or_else(|| base.join("saanru.lock"));
    let graph = crate::registry::graph::of(&root).map_err(|p| match p.line {
        0 => p.msg,
        line => format!("{}:{line}: {}", p.file.display(), p.msg),
    })?;
    let program = loader::load(&root, None, &graph, None).map_err(|errors| {
        errors
            .into_iter()
            .map(|e| format!("{}:{}:{}: {}", e.file, e.line, e.col, e.msg))
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    let linked = graph.linked(["apple", "macos", "darwin"].iter().any(|w| target.contains(w)));
    links.splice(0..0, linked.libs);
    files.extend(linked.sources.iter().map(|s| ("source", s.package.as_str(), s.manifest.with_file_name(&s.name))));
    // What classes of `ui { }` come to depends on these.
    for package in &graph.packages {
        files.extend(package.styles.iter().map(|(f, _)| ("styles", "", f.clone())));
    }
    // So do the icons, of which only those count that the program uses, and the files that the CSS of it names.
    if graph.packages.iter().any(|p| p.icons.is_some() || !p.styles.is_empty()) {
        let said = crate::ui::lower(&mut program.clone(), &root.display().to_string(), &graph).map_err(|errors| {
            errors
                .into_iter()
                .map(|e| match e.at {
                    crate::ui::At::Program(s) => format!("{}:{}:{}: {}", s.file_name(&root.display().to_string()), s.line, s.col, e.msg),
                    crate::ui::At::File(file, line) => format!("{file}:{line}: {}", e.msg),
                })
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        files.extend(said.icons.into_iter().map(|f| ("icons", "", f)));
        files.extend(said.files.into_iter().map(|f| ("files", "", f)));
    }
    // File id zero denotes the entry. All other ids are allocated by the
    // loader, including for modules containing only further mod declarations.
    for file in std::iter::once(root.clone())
        .chain(ast::module_files().into_iter().skip(1).map(PathBuf::from))
    {
        let text = loader::read_module(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        sources.push(record(&relative(&base, &file)?, text.as_bytes()));
    }
    let mut imports = BTreeSet::new();
    let mut functions = BTreeSet::new();
    for item in program.items {
        let ast::Item::Fn(f) = item else { continue };
        let signature = format!(
            r#""name":{},"params":[{}],"returns":{}"#,
            q(&f.name),
            array(f.params.iter().map(|(_, t)| q(&t.to_string()))),
            q(&f.ret.to_string())
        );
        if let Some(symbol) = f.c_symbol {
            imports.insert(format!(r#"{{{signature},"symbol":{}}}"#, q(&symbol)));
        } else if !f.name.contains("::")
            && f.name != "main"
            && !f.name.starts_with("test_")
            && f.type_params.is_empty()
        {
            functions.insert(format!("{{{signature}}}"));
        }
    }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let cc = env::var("CC").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "cc".into());
    let compiler = tool("saanru", &exe)?;
    let driver = tool(&cc, &crate::cc::compiler()?)?;
    let mut extras = BTreeSet::new();
    for &(manager, name) in crate::packages::INPUTS {
        let input = base.join(name);
        if input.try_exists().map_err(|e| format!("{}: {e}", input.display()))? {
            files.push(("package", manager, input));
        }
    }
    for (kind, name, file) in files {
        let bytes = read(&file)?;
        extras.insert(format!(
            r#"{{"kind":{},"name":{},"file":{}}}"#,
            q(kind),
            q(name),
            record(&relative(&base, &file)?, &bytes)
        ));
    }
    let body = format!(
        r#"{PREFIX}  "package":{identity},
  "entry":{},
  "sources":[{}],
  "links":[{}],
  "frameworks":[{}],
  "link_flags":[{}],
  "externs":[{}],
  "adapter_candidates":[{}],
  "artifacts":[{}],
  "version":{},
  "compiler":{compiler},
  "host":{},
  "target":{},
  "cc":{driver},
  "cc_flags":{}
}}
"#,
        q(&relative(&base, &root)?),
        array(sources),
        array(links.iter().map(|s| q(s))),
        array(linked.frameworks.iter().map(|s| q(s))),
        array(linked.written.iter().map(|s| q(s))),
        array(imports),
        array(functions),
        array(extras),
        q(crate::VERSION),
        q(&host),
        q(target),
        q(flags)
    );
    if verify {
        let saved = read(&path)?;
        if saved != body.as_bytes() {
            let line = saved
                .split(|&b| b == b'\n')
                .zip(body.lines())
                .position(|(a, b)| a != b.as_bytes());
            let field = line
                .and_then(|i| body.lines().nth(i))
                .and_then(|s| s.split_once(':'))
                .map_or("contents", |(key, _)| key.trim());
            return Err(format!("{}: lock mismatch in {field}", path.display()));
        }
        Ok(("verified", path, body))
    } else {
        write_lock(&path, &body)?;
        Ok(("wrote", path, body))
    }
}

fn array(items: impl IntoIterator<Item = String>) -> String {
    items.into_iter().collect::<Vec<_>>().join(",")
}
fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}
fn canonical(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))
}
pub fn relative(base: &Path, path: &Path) -> Result<String, String> {
    if path.starts_with(loader::BUNDLED) {
        return Ok(path.display().to_string());
    }
    let full = canonical(path)?;
    let shared = base
        .components()
        .zip(full.components())
        .take_while(|(a, b)| a == b)
        .count();
    let mut result = PathBuf::new();
    for _ in base.components().skip(shared) {
        result.push("..");
    }
    result.extend(full.components().skip(shared));
    result
        .to_str()
        .map(|s| s.replace(std::path::MAIN_SEPARATOR, "/"))
        .ok_or_else(|| "non-UTF8 path".into())
}
fn record(path: &str, bytes: &[u8]) -> String {
    format!(r#"{{"path":{},"sha256":"{}"}}"#, q(path), sha256(bytes))
}
fn tool(name: &str, path: &Path) -> Result<String, String> {
    Ok(format!(
        r#"{{"name":{},"sha256":"{}"}}"#,
        q(name),
        sha256(&read(path)?)
    ))
}
fn write_lock(path: &Path, body: &str) -> Result<(), String> {
    if path.try_exists().map_err(|e| e.to_string())? && !read(path)?.starts_with(PREFIX.as_bytes())
    {
        return Err(format!("refusing to replace non-lock {}", path.display()));
    }
    let tmp = path.with_file_name(format!(".saanru.lock.{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    file.write_all(body.as_bytes())
        .and_then(|_| fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("{}: {e}", path.display())
        })
}

// FIPS 180-4 SHA-256, kept local so replay needs no digest executable.
pub fn sha256(data: &[u8]) -> String {
    let mut all = Sha256::new();
    all.update(data);
    all.finish()
}

/// The same for data that comes in pieces.
pub struct Sha256 {
    state: [u32; 8],
    /// The start of the next block, `len % 64` bytes.
    rest: [u8; 64],
    len: u64,
}

impl Sha256 {
    pub fn new() -> Self {
        let state = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        Sha256 { state, rest: [0; 64], len: 0 }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        let have = (self.len % 64) as usize;
        self.len += data.len() as u64;
        if have > 0 {
            let more = data.len().min(64 - have);
            self.rest[have..have + more].copy_from_slice(&data[..more]);
            data = &data[more..];
            if have + more < 64 {
                return;
            }
            let block = self.rest;
            self.block(&block);
        }
        let blocks = data.chunks_exact(64);
        let rest = blocks.remainder();
        blocks.for_each(|b| self.block(b));
        self.rest[..rest.len()].copy_from_slice(rest);
    }

    pub fn finish(mut self) -> String {
        let bits = (self.len * 8).to_be_bytes();
        let have = (self.len % 64) as usize;
        let mut padding = [0u8; 72];
        padding[0] = 128;
        let zeros = if have < 56 { 56 - have } else { 120 - have };
        padding[zeros..zeros + 8].copy_from_slice(&bits);
        self.update(&padding[..zeros + 8]);
        self.state.iter().map(|n| format!("{n:08x}")).collect()
    }

    fn block(&mut self, block: &[u8]) {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
            0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
            0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
            0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
            0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
            0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
            0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];
        let mut w = [0u32; 64];
        for (word, bytes) in w.iter_mut().zip(block.chunks_exact(4)) {
            *word = u32::from_be_bytes(bytes.try_into().unwrap());
        }
        for i in 16..64 {
            let x = w[i - 15];
            let y = w[i - 2];
            let s = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
            let t = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s)
                .wrapping_add(w[i - 7])
                .wrapping_add(t);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let t = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let u = h
                .wrapping_add(s)
                .wrapping_add((e & f) ^ (!e & g))
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let v = t.wrapping_add((a & b) ^ (a & c) ^ (b & c));
            [a, b, c, d, e, f, g, h] = [u.wrapping_add(v), a, b, c, d.wrapping_add(u), e, f, g];
        }
        for (slot, v) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(v);
        }
    }
}
