//! The C compiler: which one, or what to install when there is none.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// At -O0 GCC emits unused static functions, including every bundled std
/// wrapper. Discard their sections on ELF so only live externs need a library.
pub fn unused_sections<'a>(linux: bool, level: &'a str, flags: impl Iterator<Item = &'a str>) -> &'static [&'static str] {
    if linux && flags.filter_map(|s| s.strip_prefix("-O")).last().unwrap_or(level) == "0" {
        &["-ffunction-sections", "-fdata-sections", "-Wl,--gc-sections"]
    } else {
        &[]
    }
}

/// Ubuntu has GCC guard the stack in every function whose variables have an address, which are
/// most small ones that give back a text. What a program writes to is checked or proved, so this
/// leaves the guard where macOS has it: in functions with an array of bytes.
pub fn stack_guard(linux: bool) -> &'static [&'static str] {
    if linux { &["-fstack-protector"] } else { &[] }
}

/// What a program that catches run-time errors has in its C: `SAANRU_OWNER(drop)` at a variable
/// has `drop` called when an error leaves the function.
pub const UNWINDS: &str = "#define SAANRU_UNWINDS 1\n#define SAANRU_OWNER(drop) __attribute__((cleanup(drop)))\n";
/// The same in others, whose errors end the program.
pub const ENDS: &str = "#define SAANRU_OWNER(drop)\n";

/// C compilers only make the tables that this takes when they are asked to. Nothing else in the
/// program gets slower because of them.
pub fn unwinding(c: &str) -> &'static [&'static str] {
    if c.contains(UNWINDS) { &["-fexceptions"] } else { &[] }
}

/// The same for a page. Clang only makes exceptions of WebAssembly of a cleanup in C++, so there the C of a
/// program is valid C++ too. A loop without an end is one in both, and
/// what `(T){ ... }` makes lives as long as in C, where C++ ends it with the expression. A page that keeps the stacks of tasks
/// knows the exceptions of the standard, not only those that came before them.
///
/// The other way is to note each owner in a list while it lives, and to have the page forget the stack.
/// Against the same program without either (M5 Pro, Node.js 24, best of 35 rounds), exceptions made it 5%
/// larger, and work with many short texts 14% and with a `Vec` of structs 5% slower. The list made it 7%
/// larger, and these 17% and 37% slower. An `attempt` that fails takes 1.4 us with exceptions.
pub const WEB_UNWINDING: &[&str] = &["-x", "c++", "-std=gnu++20", "-nostdinc++", "-fno-rtti", "-fno-finite-loops", "-Xclang", "-disable-lifetime-markers", "-fwasm-exceptions",
    "-mllvm", "-wasm-enable-sjlj", "-mllvm", "-wasm-use-legacy-eh=false", "-w", "-Wno-address-of-temporary", "-Wno-c++11-narrowing"];

/// The libraries of the system that the C in `c` needs. They come after everything that
/// may need them: on Linux the order counts.
pub fn system_libraries(linux: bool, c: &str) -> &'static [&'static str] {
    if linux && c.contains("#include <dlfcn.h>") { &["-lm", "-ldl"] } else { &["-lm"] }
}

/// What makes an addon for Node.js of the C in a program, instead of the program itself.
pub fn addon_flags(apple: bool) -> &'static [&'static str] {
    // Node.js has the functions that it calls.
    if apple { &["-shared", "-fPIC", "-fvisibility=hidden", "-Wl,-undefined,dynamic_lookup"] } else { &["-shared", "-fPIC", "-fvisibility=hidden"] }
}

/// Compiles what starts such a program: the other half of the C file `c`, which has the
/// `addon` in it.
pub fn launcher(cc: &Path, c: &Path, addon: &Path, out: &Path) -> std::process::Command {
    let mut cmd = std::process::Command::new(cc);
    cmd.args(["-std=c11", "-O1", "-w", "-o"]).arg(out).arg(format!("-DSAANRU_LAUNCHER={}", crate::codegen_c::c_string(&addon.display().to_string()))).arg(c);
    cmd
}

/// Whether `path` can be run. A shell skips the files on the PATH that cannot.
fn runs(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    path.is_file()
}

pub fn on_path(program: &OsStr) -> Option<PathBuf> {
    let mut file = program.to_os_string();
    if !file.to_string_lossy().ends_with(std::env::consts::EXE_SUFFIX) {
        file.push(std::env::consts::EXE_SUFFIX);
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(&file)).find(|p| runs(p))
}

/// What gets a C compiler on this system.
fn how_to_install() -> &'static str {
    if cfg!(target_os = "macos") {
        return "install one with `xcode-select --install`";
    }
    if cfg!(windows) {
        return "native programs need Unix, so install Saanru in WSL for them";
    }
    let managers = [
        ("apt-get", "install one with `apt install build-essential`"),
        ("dnf", "install one with `dnf install gcc`"),
        ("yum", "install one with `yum install gcc`"),
        ("apk", "install one with `apk add build-base`"),
        ("pacman", "install one with `pacman -S gcc`"),
        ("zypper", "install one with `zypper install gcc`"),
    ];
    managers.iter().find(|(tool, _)| on_path(OsStr::new(tool)).is_some()).map_or("install `gcc` or `clang`", |(_, how)| how)
}

/// The C compiler, or why there is none. macOS ships a `cc` that only opens an
/// installer window until the developer tools are there.
pub fn compiler() -> Result<PathBuf, String> {
    let set = std::env::var_os("CC").filter(|v| !v.is_empty());
    let name = set.clone().unwrap_or_else(|| OsString::from("cc"));
    let path = if Path::new(&name).components().count() > 1 { Some(PathBuf::from(&name)).filter(|p| runs(p)) } else { on_path(&name) };
    let Some(path) = path else {
        let shown = name.to_string_lossy();
        return Err(if shown.contains(char::is_whitespace) {
            format!("`CC` names one program, and there is none called `{}`; flags go in --cc-flags", shown)
        } else if set.is_some() {
            format!("there is no C compiler `{}`, which `CC` names", shown)
        } else {
            format!("there is no C compiler, `cc` is not on the PATH; {}", how_to_install())
        });
    };
    if cfg!(target_os = "macos") && path.starts_with("/usr/bin") {
        let tools = [
            "/Library/Developer/CommandLineTools/usr/bin",
            "/var/db/xcode_select_link",
            "/Applications/Xcode.app",
        ];
        if std::env::var_os("DEVELOPER_DIR").is_none() && !tools.iter().any(|t| Path::new(t).exists()) {
            return Err(format!("there is no C compiler; {}", how_to_install()));
        }
    }
    Ok(path)
}

/// Inputs shared by native executable and passing-test caches. Compiler wrappers with
/// private inputs can set SAANRU_CC_ID to their build identity, or "off" to skip reuse.
pub fn fingerprint(cc: &Path) -> Option<String> {
    if std::env::var_os("SAANRU_CC_ID").as_deref() == Some(OsStr::new("off")) { return None; }
    let mut stamp = file_identity(cc)?;
    stamp.push_str(&format!(" {:?} {:?}", std::env::current_dir().ok()?, variables(&[])));
    Some(crate::lock::sha256(stamp.as_bytes()))
}

/// The same for files of Saanru itself, which every folder and every shell can share.
pub fn fingerprint_anywhere(cc: &Path) -> Option<String> {
    let stamp = format!("{} {:?}", file_identity(cc)?, variables(&["CC", "PATH", "SAANRU_CC_ID"]));
    Some(crate::lock::sha256(stamp.as_bytes()))
}

/// The settings that compilers look at, without some of them.
fn variables(but: &[&str]) -> Vec<(OsString, OsString)> {
    let names = ["CC", "PATH", "CFLAGS", "CPPFLAGS", "CXXFLAGS", "LDFLAGS", "CPATH", "C_INCLUDE_PATH", "CPLUS_INCLUDE_PATH", "LIBRARY_PATH",
        "COMPILER_PATH", "GCC_EXEC_PREFIX", "SDKROOT", "DEVELOPER_DIR", "MACOSX_DEPLOYMENT_TARGET", "IPHONEOS_DEPLOYMENT_TARGET",
        "LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "SAANRU_CC_ID"];
    let mut vars: Vec<_> = std::env::vars_os().filter(|(n, _)| n.to_str().is_some_and(|n|
        !but.contains(&n) && (names.contains(&n) || n.starts_with("NIX_")))).collect();
    vars.sort();
    vars
}

/// Identity of an installed executable, including replacements at the same path.
pub fn file_identity(file: &Path) -> Option<String> {
    let path = file.canonicalize().ok()?;
    let meta = path.metadata().ok()?;
    let stamp = format!("{file:?} {path:?} {} {:?}", meta.len(), meta.modified().ok()?);
    #[cfg(unix)]
    let stamp = {
        use std::os::unix::fs::MetadataExt;
        format!("{stamp} {} {} {} {}", meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
    };
    Some(stamp)
}
