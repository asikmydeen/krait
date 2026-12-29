//! The half of `std::ui::run` that is of the system. It is the same for every program, so it is
//! compiled once and kept with the programs in the cache.

use crate::cache;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::process::Command;

/// The first one includes the others, by these names.
const MAC: [(&str, &str); 7] = [
    ("window.m", include_str!("../../runtime/window.m")),
    ("window/shared.h", include_str!("../../runtime/window/shared.h")),
    ("window/events.c", include_str!("../../runtime/window/events.c")),
    ("window/film.c", include_str!("../../runtime/window/film.c")),
    ("window/planes.c", include_str!("../../runtime/window/planes.c")),
    ("window/draw.c", include_str!("../../runtime/window/draw.c")),
    ("window/metal.m", include_str!("../../runtime/window/metal.m")),
];
/// The same for Linux.
const LINUX: [(&str, &str); 15] = [
    ("window/linux.c", include_str!("../../runtime/window/linux.c")),
    ("window/shared.h", include_str!("../../runtime/window/shared.h")),
    ("window/events.c", include_str!("../../runtime/window/events.c")),
    ("window/film.c", include_str!("../../runtime/window/film.c")),
    ("window/planes.c", include_str!("../../runtime/window/planes.c")),
    ("window/draw.c", include_str!("../../runtime/window/draw.c")),
    ("window/shaders/shaders.h", include_str!("../../runtime/window/shaders/shaders.h")),
    ("window/vulkan.c", include_str!("../../runtime/window/vulkan.c")),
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
pub fn build(target: Option<&str>, static_link: bool) -> Result<(PathBuf, Vec<String>), String> {
    if cfg!(target_os = "macos") {
        let arch = match target {
            None => None,
            Some("aarch64-apple-darwin" | "arm64-apple-darwin") => Some("arm64"),
            Some("x86_64-apple-darwin") => Some("x86_64"),
            Some(t) => return Err(format!("a program with a window is built on the system that it is for, and `{t}` is not this one")),
        };
        let mut clang = Command::new("clang");
        clang.args(["-fobjc-arc", "-O2", "-w"]);
        if let Some(arch) = arch {
            clang.args(["-arch", arch]);
        }
        let object = compile(&MAC, clang, arch)?;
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
    let mut cc = Command::new(crate::cc::compiler()?);
    cc.args(["-std=c11", "-O2", "-w", "-pthread"]).args(crate::cc::stack_guard(true));
    Ok((compile(&LINUX, cc, None)?, vec!["-ldl".to_string()]))
}

/// Compiles these files as one with `cc`, unless the cache has what comes out.
fn compile(files: &[(&str, &str)], mut cc: Command, arch: Option<&str>) -> Result<PathBuf, String> {
    let root = cache::root().ok_or("no cache directory: set HOME or KRAIT_CACHE")?;
    let mut h = DefaultHasher::new();
    (files, arch, std::env::var_os("SDKROOT"), std::env::var_os("MACOSX_DEPLOYMENT_TARGET"), std::env::var_os("DEVELOPER_DIR")).hash(&mut h);
    let dir = root.join("window");
    let object = dir.join(format!("{:016x}.o", h.finish()));
    if object.is_file() {
        return Ok(object);
    }
    let denied = |e: std::io::Error| format!("cannot write the cache in {}: {} (KRAIT_CACHE sets another place)", root.display(), e);
    cache::private_dir(&dir).map_err(denied)?;
    // In a folder of its own until it is whole, since another build may be at the same.
    let own = dir.join(std::process::id().to_string());
    let made = own.join("window.o");
    let written = files.iter().try_for_each(|(name, text)| {
        let path = own.join(name);
        std::fs::create_dir_all(path.parent().unwrap_or(&own))?;
        std::fs::write(path, text)
    });
    let done = written.map_err(denied).and_then(|()| {
        let name = cc.get_program().to_string_lossy().into_owned();
        let out = cc.arg("-c").arg(own.join(files[0].0)).arg("-o").arg(&made).output().map_err(|e| format!("cannot run `{}`, which a window needs: {}", name, e))?;
        if !out.status.success() {
            return Err(format!("`{}` failed with {}\n{}", name, out.status, String::from_utf8_lossy(&out.stderr).trim_end()));
        }
        std::fs::rename(&made, &object).map_err(denied)
    });
    let _ = std::fs::remove_dir_all(&own);
    done.map(|()| object)
}
