//! The half of `std::ui::run` that is of the system, and what else is Objective-C. It is the same for every program, so it is
//! compiled once and kept with the programs in the cache.

use crate::objects::{self, Code, Object};
use crate::ui::files::File;
use std::path::Path;

/// The first one includes the others, by these names.
const MAC: [(&str, &str); 15] = [
    ("window.m", include_str!("../../runtime/window.m")),
    ("window/shared.h", include_str!("../../runtime/window/shared.h")),
    ("window/events.c", include_str!("../../runtime/window/events.c")),
    ("window/film.c", include_str!("../../runtime/window/film.c")),
    ("window/planes.c", include_str!("../../runtime/window/planes.c")),
    ("window/draw.c", include_str!("../../runtime/window/draw.c")),
    ("window/fonts.c", include_str!("../../runtime/window/fonts.c")),
    ("window/caret.c", include_str!("../../runtime/window/caret.c")),
    ("window/canvas.c", include_str!("../../runtime/window/canvas.c")),
    ("window/metal.m", include_str!("../../runtime/window/metal.m")),
    ("window/remake.c", include_str!("../../runtime/window/remake.c")),
    ("window/apple.m", include_str!("../../runtime/window/apple.m")),
    ("window/system.m", include_str!("../../runtime/window/system.m")),
    ("window/drop.c", include_str!("../../runtime/window/drop.c")),
    ("window/told.c", include_str!("../../runtime/window/told.c")),
];
/// The same for the iPhone and the iPad.
const IOS: [(&str, &str); 18] = [
    ("window/ios.m", include_str!("../../runtime/window/ios.m")),
    ("window/typing.m", include_str!("../../runtime/window/typing.m")),
    ("window/device.m", include_str!("../../runtime/window/device.m")),
    ("window/voice.m", include_str!("../../runtime/window/voice.m")),
    ("window/steps.m", include_str!("../../runtime/window/steps.m")),
    ("window/shared.h", include_str!("../../runtime/window/shared.h")),
    ("window/events.c", include_str!("../../runtime/window/events.c")),
    ("window/film.c", include_str!("../../runtime/window/film.c")),
    ("window/planes.c", include_str!("../../runtime/window/planes.c")),
    ("window/draw.c", include_str!("../../runtime/window/draw.c")),
    ("window/fonts.c", include_str!("../../runtime/window/fonts.c")),
    ("window/caret.c", include_str!("../../runtime/window/caret.c")),
    ("window/canvas.c", include_str!("../../runtime/window/canvas.c")),
    ("window/metal.m", include_str!("../../runtime/window/metal.m")),
    ("window/remake.c", include_str!("../../runtime/window/remake.c")),
    ("window/apple.m", include_str!("../../runtime/window/apple.m")),
    ("window/drop.c", include_str!("../../runtime/window/drop.c")),
    ("window/told.c", include_str!("../../runtime/window/told.c")),
];
/// The same for Linux.
const LINUX: [(&str, &str); 23] = [
    ("window/linux.c", include_str!("../../runtime/window/linux.c")),
    ("window/shared.h", include_str!("../../runtime/window/shared.h")),
    ("window/events.c", include_str!("../../runtime/window/events.c")),
    ("window/film.c", include_str!("../../runtime/window/film.c")),
    ("window/planes.c", include_str!("../../runtime/window/planes.c")),
    ("window/draw.c", include_str!("../../runtime/window/draw.c")),
    ("window/fonts.c", include_str!("../../runtime/window/fonts.c")),
    ("window/caret.c", include_str!("../../runtime/window/caret.c")),
    ("window/canvas.c", include_str!("../../runtime/window/canvas.c")),
    ("window/shaders/shaders.h", include_str!("../../runtime/window/shaders/shaders.h")),
    ("window/vulkan.c", include_str!("../../runtime/window/vulkan.c")),
    ("window/remake.c", include_str!("../../runtime/window/remake.c")),
    ("window/drop.c", include_str!("../../runtime/window/drop.c")),
    ("window/told.c", include_str!("../../runtime/window/told.c")),
    ("window/session.c", include_str!("../../runtime/window/session.c")),
    ("window/carry.c", include_str!("../../runtime/window/carry.c")),
    ("window/pango.c", include_str!("../../runtime/window/pango.c")),
    ("window/desktop.c", include_str!("../../runtime/window/desktop.c")),
    ("window/input.c", include_str!("../../runtime/window/input.c")),
    ("window/x11.c", include_str!("../../runtime/window/x11.c")),
    ("window/atspi.c", include_str!("../../runtime/window/atspi.c")),
    ("window/wayland.c", include_str!("../../runtime/window/wayland.c")),
    ("window/wayland/protocols.h", include_str!("../../runtime/window/wayland/protocols.h")),
];
const FRAMEWORKS: [&str; 7] = ["AppKit", "CoreText", "Metal", "QuartzCore", "CoreGraphics", "UniformTypeIdentifiers", "ImageIO"];
const IOS_FRAMEWORKS: [&str; 9] = ["UIKit", "Foundation", "CoreText", "Metal", "QuartzCore", "CoreGraphics", "UniformTypeIdentifiers", "ImageIO", "UserNotifications"];

/// The object file, and what has to be linked with it.
pub fn build(target: Option<&str>, static_link: bool) -> Result<(Object, Vec<String>), String> {
    let all_of = |names: &[&str]| names.iter().flat_map(|f| ["-framework".to_string(), f.to_string()]).collect();
    if target.is_some_and(crate::phone::is_target) {
        let machine = flags_of(target)?;
        let machine: Vec<&str> = machine.iter().map(String::as_str).collect();
        let object = compile(&IOS, &[], &clang()?, &[&["-fobjc-arc", "-O2", "-w"], machine.as_slice()].concat())?;
        return Ok((object, all_of(&IOS_FRAMEWORKS)));
    }
    if cfg!(target_os = "macos") {
        let arch = match target {
            None => None,
            Some("aarch64-apple-darwin" | "arm64-apple-darwin") => Some("arm64"),
            Some("x86_64-apple-darwin") => Some("x86_64"),
            Some(t) => return Err(format!("a program with a window is built on the system that it is for, and `{t}` is not this one")),
        };
        let object = compile(&MAC, &[], &clang()?, &[&["-fobjc-arc", "-O2", "-w"], arch_flags(arch).as_slice()].concat())?;
        return Ok((object, all_of(&FRAMEWORKS)));
    }
    if !cfg!(target_os = "linux") {
        return Err("`std::ui::run` works on macOS and Linux only so far; `std::ui::test` works everywhere".to_string());
    }
    let here = [std::env::consts::ARCH, "linux"];
    if let Some(t) = target.filter(|t| !here.iter().all(|part| t.split('-').any(|p| p == *part))) {
        return Err(format!("a program with a window is built on the system that it is for, and `{t}` is not this one"));
    }
    if static_link {
        return Err("a window opens libraries of the system when it runs, which a program with `--static` cannot".to_string());
    }
    let flags = [&["-std=c11", "-O2", "-w", "-pthread"], crate::cc::stack_guard(true)].concat();
    Ok((compile(&LINUX, &[], &crate::cc::compiler()?, &flags)?, vec!["-ldl".to_string()]))
}

/// What a phone encrypts connections with, and what has to be linked with it.
pub fn wire(target: Option<&str>) -> Result<(Object, Vec<String>), String> {
    let machine = flags_of(target)?;
    let machine: Vec<&str> = machine.iter().map(String::as_str).collect();
    let object = compile(&[("tls_phone.m", include_str!("../../runtime/tls_phone.m"))], &[], &clang()?, &[&["-fobjc-arc", "-O2", "-w"], machine.as_slice()].concat())?;
    Ok((object, ["Foundation", "Network", "Security"].iter().flat_map(|f| ["-framework".to_string(), f.to_string()]).collect()))
}

fn clang() -> Result<std::path::PathBuf, String> {
    crate::cc::on_path("clang".as_ref()).ok_or("there is no `clang` on the PATH, which a window needs; install it with `xcode-select --install`".to_string())
}

fn arch_flags(arch: Option<&'static str>) -> Vec<&'static str> {
    arch.iter().flat_map(|a| ["-arch", a]).collect()
}

/// What clang on a Mac needs for this target.
fn flags_of(target: Option<&str>) -> Result<Vec<String>, String> {
    match target {
        Some(t) if crate::phone::is_target(t) => crate::phone::flags(t),
        _ => Ok(arch_flags(target.map(|t| if t.starts_with("x86_64") { "x86_64" } else { "arm64" })).into_iter().map(str::to_string).collect()),
    }
}

/// An object with the bytes of these files, which `kw_file` in it gives by their numbers. The assembler takes them as they are.
pub fn files(all: &[File], target: Option<&str>) -> Result<Object, String> {
    let is_mac = cfg!(target_os = "macos");
    let machine = if is_mac { flags_of(target)? } else { Vec::new() };
    let mut text = String::from(
        "#include <stdint.h>\n#ifdef __APPLE__\n#define FILE_OF(n) __asm__(\".section __TEXT,__const\\n.globl _kw_file_\" #n \"\\n.p2align 4\\n_kw_file_\" #n \":\\n.incbin \\\"\" #n \"\\\"\\n.byte 0\\n.text\\n\"); extern const char kw_file_##n[];\n\
         #else\n#define FILE_OF(n) __asm__(\".pushsection .rodata\\n.globl kw_file_\" #n \"\\n.p2align 4\\nkw_file_\" #n \":\\n.incbin \\\"\" #n \"\\\"\\n.byte 0\\n.popsection\\n\"); extern const char kw_file_##n[];\n#endif\n",
    );
    (0..all.len()).for_each(|i| text += &format!("FILE_OF({i})\n"));
    let list = |f: &dyn Fn(usize) -> String| (0..all.len()).map(f).collect::<Vec<_>>().join(", ");
    text += &format!("static const char* const starts[] = {{ {} }};\nstatic const int64_t sizes[] = {{ {} }};\n", list(&|i| format!("kw_file_{i}")), list(&|i| all[i].bytes.len().to_string()));
    text += "const char* kw_file(int64_t i, int64_t* n) { *n = sizes[i]; return starts[i]; }\n";
    let bytes: Vec<&[u8]> = all.iter().map(|f| f.bytes.as_slice()).collect();
    let cc = if is_mac { clang()? } else { crate::cc::compiler()? };
    compile(&[("files.c", &text)], &bytes, &cc, &machine.iter().map(String::as_str).collect::<Vec<_>>())
}

/// Compiles these files as one with `cc`, unless the cache has what comes out. It finds `bytes` under their numbers.
fn compile(files: &[(&str, &str)], bytes: &[&[u8]], cc: &Path, flags: &[&str]) -> Result<Object, String> {
    let flags: Vec<String> = flags.iter().map(|f| f.to_string()).collect();
    let toolchain = crate::cc::fingerprint_anywhere(cc);
    objects::compile(cc, toolchain.as_deref(), &flags, &Code::Own(files, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    #[test]
    fn files_come_back_whole() {
        if cfg!(windows) || crate::cc::compiler().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("saanru-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // What a text in C would need signs for, and a file with nothing in it.
        let all = [vec![0, 34, 92, 10, 255, 63, 63, 47], Vec::new(), (0..=255).collect::<Vec<u8>>()];
        let files_of: Vec<File> = all.iter().map(|b| File { path: PathBuf::new(), bytes: b.clone(), name: String::new() }).collect();
        let object = files(&files_of, None).unwrap();
        let c = dir.join("main.c");
        std::fs::write(&c, "#include <stdint.h>\n#include <stdio.h>\nextern const char* kw_file(int64_t i, int64_t* n);\nint main(void) { for (int i = 0; i < 3; i++) { int64_t n; const char* s = kw_file(i, &n); printf(\"%lld:\", (long long)n); for (int64_t k = 0; k <= n; k++) printf(\" %d\", (unsigned char)s[k]); puts(\"\"); } return 0; }\n").unwrap();
        let built = Command::new(crate::cc::compiler().unwrap()).arg(&c).arg(&object.path).arg("-o").arg(dir.join("main")).status().unwrap();
        assert!(built.success());
        let said = String::from_utf8(Command::new(dir.join("main")).output().unwrap().stdout).unwrap();
        let wanted: String = all.iter().map(|b| format!("{}:{} 0\n", b.len(), b.iter().map(|x| format!(" {}", x)).collect::<String>())).collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(said, wanted);
    }
}
