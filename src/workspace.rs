//! Run the existing package commands in each explicitly named workspace member.

use crate::manifest;
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

const USAGE: &str = "saanru workspace list|grants [--json]\nsaanru workspace check|test|install [member options]";

struct Member { name: String, dir: PathBuf, entry: PathBuf, library: bool }

/// A checkout may name a version. Only the user's installation directory supplies executables.
fn selected_toolchain() -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    for dir in cwd.ancestors() {
        let path = dir.join(manifest::MANIFEST_FILE);
        let source = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        let doc = crate::toml::parse(&source).map_err(manifest::Error::from).map_err(|e| format!("{}: {e}", path.display()))?;
        let Some((pin, _)) = manifest::toolchain(&doc).map_err(|e| format!("{}: {e}", path.display()))? else { continue };
        if pin == env!("CARGO_PKG_VERSION") { break; }
        let root = std::env::var_os("SAANRU_TOOLCHAINS").map(PathBuf::from).filter(|p| p.is_absolute())
            .ok_or_else(|| format!("this project requires Saanru {pin}; set SAANRU_TOOLCHAINS to the absolute directory containing the installed compilers"))?;
        let exe = root.join(&pin).join("bin").join(format!("saanru{}", std::env::consts::EXE_SUFFIX));
        let version = Command::new(&exe).arg("version").output().map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
        if !version.status.success() || std::str::from_utf8(&version.stdout).unwrap_or("").trim_end() != format!("saanru {pin}") {
            return Err(format!("{} must report Saanru {pin}", exe.display()));
        }
        return Ok(exe);
    }
    std::env::current_exe().map_err(|e| e.to_string())
}

pub fn toolchain(args: &[OsString]) -> ExitCode {
    const USAGE: &str = "saanru toolchain exec <command> [arguments]";
    if matches!(args, [s] if s == "--help" || s == "-h") { println!("{USAGE}"); return ExitCode::SUCCESS; }
    let Some((mode, argv)) = args.split_first() else { return crate::refuse(false, USAGE) };
    if mode != "exec" || argv.is_empty() { return crate::refuse(false, USAGE); }
    let exe = match selected_toolchain() { Ok(exe) => exe, Err(msg) => return crate::refuse(false, &msg) };
    let mut child = Command::new(exe);
    child.args(argv);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        crate::refuse(false, &format!("cannot start selected compiler: {}", child.exec()))
    }
    #[cfg(not(unix))]
    match child.status() {
        Ok(status) => ExitCode::from(status.code().unwrap_or(1) as u8),
        Err(e) => crate::refuse(false, &format!("cannot start selected compiler: {e}")),
    }
}

fn members() -> Result<Vec<Member>, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    for dir in cwd.ancestors() {
        let path = dir.join(manifest::MANIFEST_FILE);
        if !path.is_file() { continue; }
        let root = manifest::load_own(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let Some(paths) = root.members else { continue };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for member in paths {
            let path = dir.join(&member).join(manifest::MANIFEST_FILE);
            let file = path.canonicalize().map_err(|e| format!("cannot open {}: {e}", path.display()))?;
            if !seen.insert(file.clone()) { return Err(format!("duplicate workspace member `{}`", member.display())); }
            let pkg = manifest::load_own(&file).map_err(|e| format!("{}: {e}", path.display()))?;
            let name = pkg.name.clone().unwrap_or_else(|| member.display().to_string());
            let mut entry = pkg.entry_path();
            let lib = pkg.dir.join("src/lib.snru");
            if !pkg.explicit_entry && !entry.exists() && lib.is_file() { entry = lib.clone(); }
            out.push(Member { name, dir: pkg.dir, library: entry == lib, entry });
        }
        return Ok(out);
    }
    Err("no workspace found; add `[workspace]` with a `members` list in saanru.toml".into())
}

/// The variables with folders in them. Those that are relative start where the command was given,
/// and each member gets it in a folder of its own.
fn folders() -> std::io::Result<Vec<(&'static str, OsString)>> {
    let cwd = std::env::current_dir()?;
    let set = |name: &'static str| std::env::var(name).ok().filter(|v| !v.is_empty()).map(|v| (name, v));
    let cache = set("SAANRU_CACHE").map(|(n, v)| (n, cwd.join(v).into_os_string()));
    let registry = set("SAANRU_REGISTRY").filter(|(_, v)| !crate::registry::is_url(v)).map(|(n, v)| (n, cwd.join(v).into_os_string()));
    let modules = set("SAANRU_PATH").map(|(n, v)| (n, v.split(':').map(|d| cwd.join(d).into_os_string()).collect::<Vec<_>>().join(":".as_ref())));
    Ok([cache, registry, modules].into_iter().flatten().collect())
}

pub fn run(args: &[String]) -> ExitCode {
    if matches!(args.first().map(String::as_str), Some("--help" | "-h")) { println!("{USAGE}"); return ExitCode::SUCCESS; }
    let Some((cmd, options)) = args.split_first() else { return crate::refuse(false, USAGE) };
    let json = options.iter().any(|v| v == "--json");
    // What the tests to run have in their names.
    let mut filter = None;
    match cmd.as_str() {
        "list" | "grants" if options.is_empty() || options == ["--json"] => {}
        "check" | "test" | "install" => {
            let line = match crate::flags::read(cmd, options) {
                Ok(line) => line,
                Err(msg) => return crate::refuse(json, &msg),
            };
            if !line.files.is_empty() || line.dashes || line.has("--watch") {
                return crate::refuse(json, "workspace commands use the declared member entries; pass only member options");
            }
            if !line.has("--list") { filter = line.value("--filter").map(str::to_owned); }
        }
        _ => return crate::refuse(json, USAGE),
    }
    let members = match members() {
        Ok(members) => members,
        Err(msg) => return crate::refuse(json, &msg),
    };
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return crate::refuse(json, &e.to_string()),
    };
    let folders = match folders() {
        Ok(folders) => folders,
        Err(e) => return crate::refuse(json, &format!("cannot read the working directory: {e}")),
    };
    let mut code = 0;
    let mut matched = filter.is_none();
    for member in members {
        if cmd == "grants" {
            let graph = match crate::registry::graph::of(&member.entry) {
                Ok(graph) => graph,
                Err(e) => return crate::refuse(json, &format!("{}: {}", e.file.display(), e.msg)),
            };
            for pkg in graph.packages {
                if json {
                    let list = |v: &[String]| format!("[{}]", v.iter().map(|s| crate::json_str(s)).collect::<Vec<_>>().join(","));
                    println!("{{\"member\":{},\"package\":{},\"allow\":{},\"requires\":{}}}",
                        crate::json_str(&member.name), crate::json_str(&pkg.name),
                        pkg.effects.as_deref().map_or_else(|| "null".to_owned(), list), list(&pkg.requires));
                } else {
                    let join = |v: &[String]| if v.is_empty() { "none".to_owned() } else { v.join(", ") };
                    println!("{} / {}  allow {}  requires {}", member.name, pkg.name,
                        pkg.effects.as_deref().map_or_else(|| "unrestricted".to_owned(), join), join(&pkg.requires));
                }
            }
            continue;
        }
        if cmd == "list" {
            if json {
                println!("{{\"name\":{},\"dir\":{}}}", crate::json_str(&member.name), crate::json_str(&member.dir.to_string_lossy()));
            } else { println!("{}\t{}", member.name, member.dir.display()); }
            continue;
        }
        let start = |more: Option<&str>| {
            let mut child = Command::new(&exe);
            child.current_dir(&member.dir).envs(folders.iter().map(|(n, v)| (n, v))).arg(cmd).args(options).args(more);
            if cmd != "install" { child.arg(&member.entry); }
            child
        };
        // A member without such a test is no mistake if another one has it. One that does not
        // compile says so below.
        if filter.is_some() && start(Some("--list")).output().is_ok_and(|o| o.status.success() && o.stdout.is_empty()) { continue; }
        matched = true;
        let library = cmd == "check" && member.library && !options.iter().any(|o| o == "--lib");
        match start(library.then_some("--lib")).status() {
            Ok(s) if s.success() => {}
            Ok(s) => code = code.max(s.code().unwrap_or(1).clamp(1, 255) as u8),
            Err(e) => { eprintln!("error: cannot start Saanru in {}: {e}", member.dir.display()); code = code.max(1); }
        }
    }
    match filter {
        Some(text) if !matched => crate::refuse(json, &format!("no test in the workspace matches `{text}`; use `--list` to see test names")),
        _ => ExitCode::from(code),
    }
}
