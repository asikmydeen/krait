//! The half of `std::ui::run` that is Objective-C. It is the same for every program, so it is
//! compiled once and kept with the programs in the cache.

use crate::cache;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::process::Command;

const SOURCE: &str = include_str!("../../runtime/window.m");
pub const FRAMEWORKS: [&str; 7] = ["AppKit", "CoreText", "Metal", "QuartzCore", "CoreGraphics", "UniformTypeIdentifiers", "ImageIO"];

/// The object file.
pub fn build(target: Option<&str>) -> Result<PathBuf, String> {
    let arch = match target {
        None if cfg!(target_os = "macos") => None,
        Some("aarch64-apple-darwin" | "arm64-apple-darwin") if cfg!(target_os = "macos") => Some("arm64"),
        Some("x86_64-apple-darwin") if cfg!(target_os = "macos") => Some("x86_64"),
        _ => return Err("`std::ui::run` works on macOS only so far; `std::ui::test` works everywhere".to_string()),
    };
    let root = cache::root().ok_or("no cache directory: set HOME or KRAIT_CACHE")?;
    let mut h = DefaultHasher::new();
    (SOURCE, arch, std::env::var_os("SDKROOT"), std::env::var_os("MACOSX_DEPLOYMENT_TARGET"), std::env::var_os("DEVELOPER_DIR")).hash(&mut h);
    let dir = root.join("window");
    let object = dir.join(format!("{:016x}.o", h.finish()));
    if object.is_file() {
        return Ok(object);
    }
    let denied = |e: std::io::Error| format!("cannot write the cache in {}: {} (KRAIT_CACHE sets another place)", root.display(), e);
    cache::private_dir(&dir).map_err(denied)?;
    // Under names of its own until it is whole, since another build may be at the same.
    let source = dir.join(format!("{}.m", std::process::id()));
    let made = source.with_extension("o");
    std::fs::write(&source, SOURCE).map_err(denied)?;
    let mut clang = Command::new("clang");
    clang.args(["-fobjc-arc", "-O2", "-w", "-c"]).arg(&source).arg("-o").arg(&made);
    if let Some(arch) = arch {
        clang.args(["-arch", arch]);
    }
    let out = clang.output().map_err(|e| format!("cannot run `clang`, which a window needs: {}", e));
    let _ = std::fs::remove_file(&source);
    let out = out?;
    if !out.status.success() {
        return Err(format!("`clang` failed with {}\n{}", out.status, String::from_utf8_lossy(&out.stderr).trim_end()));
    }
    std::fs::rename(&made, &object).map_err(denied)?;
    Ok(object)
}
