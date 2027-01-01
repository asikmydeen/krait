//! `saanru ui css`: Tailwind, as npm installed it for the project, writes the classes that are in
//! the `.snru` files into a CSS file next to its source. The compiler only reads that file, so
//! whoever builds the program needs neither Tailwind nor Node.js.

use super::node;
use crate::manifest;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

const CLI: &str = if cfg!(windows) { "tailwindcss.cmd" } else { "tailwindcss" };

/// Where the CSS for `source` goes: `src/app.css` becomes `src/app.tailwind.css`.
pub fn output(source: &str) -> String {
    format!("{}.tailwind.css", source.strip_suffix(".css").unwrap_or(source))
}

/// The program, and the folder with packages if Tailwind would not find it by itself.
fn installed(dir: &Path) -> Option<(PathBuf, Option<PathBuf>)> {
    let in_folder = |d: &Path| Some(d.join("node_modules/.bin").join(CLI)).filter(|p| p.is_file());
    let interop = dir.join("interop/npm");
    in_folder(dir).map(|p| (p, None))
        .or_else(|| in_folder(&interop).map(|p| (p, Some(interop.join("node_modules")))))
        // A workspace of npm has the packages of all its members in one place.
        .or_else(|| dir.ancestors().skip(1).find_map(in_folder).map(|p| (p, None)))
}

/// Writes the CSS. With `watch` it does so after every change, until the user stops it.
pub fn run(watch: bool) -> Result<String, String> {
    let here = std::env::current_dir().map_err(|e| format!("cannot find the current folder: {}", e))?;
    let path = manifest::find(&here.join("saanru.toml")).ok_or("there is no `saanru.toml` here; `saanru new <dir>` makes a package")?;
    let package = manifest::load(&path).map_err(|e| e.to_string())?;
    let Some(source) = &package.tailwind else {
        return Err(format!("{} names no CSS for Tailwind; add `[ui]`, `tailwind = \"src/app.css\"`", path.display()));
    };
    if !package.dir.join(source).is_file() {
        return Err(format!("there is no {}; write `@import \"tailwindcss\";` into it", source));
    }
    let Some((cli, packages)) = installed(&package.dir) else {
        return Err("Tailwind is not installed for this project; run `saanru install npm tailwindcss` and `saanru install npm @tailwindcss/cli`".to_string());
    };
    if !node::is_there() {
        return Err("there is no `node` on the PATH, and Tailwind needs it; install Node.js 20.12 or newer".to_string());
    }
    let target = output(source);
    let mut tailwind = node::with_own_node(&cli)?;
    tailwind.current_dir(&package.dir).args(["-i", source, "-o", &target]);
    if let Some(packages) = packages {
        tailwind.env("NODE_PATH", packages);
    }
    let failed = |e: std::io::Error| format!("cannot run {}: {}", cli.display(), e);
    if watch {
        let status = tailwind.arg("--watch").status().map_err(failed)?;
        return if status.success() { Ok(String::new()) } else { Err(format!("Tailwind failed with {}", status)) };
    }
    let out = tailwind.stdin(Stdio::null()).output().map_err(failed)?;
    if !out.status.success() {
        let said = [&out.stdout[..], &out.stderr[..]].concat();
        return Err(format!("Tailwind failed with {}\n{}", out.status, String::from_utf8_lossy(&said).trim_end()));
    }
    let written = package.dir.join(&target);
    fs::metadata(&written).map_err(|e| format!("Tailwind wrote no {}: {}", target, e))?;
    Ok(format!("wrote {}", written.strip_prefix(&here).unwrap_or(&written).display()))
}
