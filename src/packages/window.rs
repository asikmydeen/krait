//! The half of `std::ui::run` that is of the system. It is the same for every program, so it is
//! compiled once and kept with the programs in the cache.

use crate::objects::{self, Code, Object};
use std::path::Path;

/// The first one includes the others, by these names.
const MAC: [(&str, &str); 10] = [
    ("window.m", include_str!("../../runtime/window.m")),
    ("window/shared.h", include_str!("../../runtime/window/shared.h")),
    ("window/events.c", include_str!("../../runtime/window/events.c")),
    ("window/film.c", include_str!("../../runtime/window/film.c")),
    ("window/planes.c", include_str!("../../runtime/window/planes.c")),
    ("window/draw.c", include_str!("../../runtime/window/draw.c")),
    ("window/metal.m", include_str!("../../runtime/window/metal.m")),
    ("window/remake.c", include_str!("../../runtime/window/remake.c")),
    ("window/system.m", include_str!("../../runtime/window/system.m")),
    ("window/drop.c", include_str!("../../runtime/window/drop.c")),
];
/// The same for Linux.
const LINUX: [(&str, &str); 18] = [
    ("window/linux.c", include_str!("../../runtime/window/linux.c")),
    ("window/shared.h", include_str!("../../runtime/window/shared.h")),
    ("window/events.c", include_str!("../../runtime/window/events.c")),
    ("window/film.c", include_str!("../../runtime/window/film.c")),
    ("window/planes.c", include_str!("../../runtime/window/planes.c")),
    ("window/draw.c", include_str!("../../runtime/window/draw.c")),
    ("window/shaders/shaders.h", include_str!("../../runtime/window/shaders/shaders.h")),
    ("window/vulkan.c", include_str!("../../runtime/window/vulkan.c")),
    ("window/remake.c", include_str!("../../runtime/window/remake.c")),
    ("window/drop.c", include_str!("../../runtime/window/drop.c")),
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

/// The object file, and what has to be linked with it.
pub fn build(target: Option<&str>, static_link: bool) -> Result<(Object, Vec<String>), String> {
    if cfg!(target_os = "macos") {
        let arch = match target {
            None => None,
            Some("aarch64-apple-darwin" | "arm64-apple-darwin") => Some("arm64"),
            Some("x86_64-apple-darwin") => Some("x86_64"),
            Some(t) => return Err(format!("a program with a window is built on the system that it is for, and `{t}` is not this one")),
        };
        let clang = crate::cc::on_path("clang".as_ref()).ok_or("there is no `clang` on the PATH, which a window needs; install it with `xcode-select --install`")?;
        let flags: Vec<&str> = ["-fobjc-arc", "-O2", "-w"].into_iter().chain(arch.iter().flat_map(|a| ["-arch", a])).collect();
        let object = compile(&MAC, &clang, &flags)?;
        return Ok((object, FRAMEWORKS.iter().flat_map(|f| ["-framework".to_string(), f.to_string()]).collect()));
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
    Ok((compile(&LINUX, &crate::cc::compiler()?, &flags)?, vec!["-ldl".to_string()]))
}

/// Compiles these files as one with `cc`, unless the cache has what comes out.
fn compile(files: &[(&str, &str)], cc: &Path, flags: &[&str]) -> Result<Object, String> {
    let flags: Vec<String> = flags.iter().map(|f| f.to_string()).collect();
    let toolchain = crate::cc::fingerprint_anywhere(cc);
    objects::compile(cc, toolchain.as_deref(), &flags, &Code::Own(files))
}
