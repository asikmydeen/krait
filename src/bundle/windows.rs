//! Cross-publish a Windows x64 WebView2 desktop host for the checked Wasm application.

use super::{build, replace, tool, write, Wish};
use std::path::{Path, PathBuf};

// Cross-publishing on Unix must produce names that can be copied to a Windows volume.
fn portable(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    let numbered = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    !name.is_empty() && !name.ends_with([' ', '.']) && !name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        && !name.chars().any(char::is_control) && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") && !numbered
}

fn portable_assets(dir: &Path) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !portable(name) || !seen.insert(name.to_lowercase()) {
            return Err(format!("cannot publish {} under its name on Windows", path.display()));
        }
        if path.is_dir() { portable_assets(&path)?; }
    }
    Ok(())
}

pub(super) fn desktop(wish: &Wish, entry: &Path, work: &Path, to: &Path) -> Result<Vec<PathBuf>, String> {
    if wish.is_universal || wish.sign.is_some() || wish.notarize.is_some() {
        return Err("the Windows host uses Windows signing tools; omit macOS signing and universal options".into());
    }
    if !portable(&wish.name) { return Err(format!("the app name `{}` cannot be used as a folder name on Windows", wish.name)); }
    if !portable(&wish.app.id) { return Err(format!("the app id `{}` cannot be used as a data folder on Windows", wish.app.id)); }
    let host = work.join("host");
    let app = work.join("windows");
    std::fs::create_dir(&host).map_err(|e| e.to_string())?;
    write(&host.join("SaanruApp.csproj"), include_str!("../../runtime/window_host/SaanruApp.csproj"))?;
    write(&host.join("Program.cs"), include_str!("../../runtime/window_host/Program.cs"))?;
    build(wish, entry, &app.join("www"), Some("web"), "")?;
    portable_assets(&app.join("www"))?;
    let dotnet = std::env::var("SAANRU_DOTNET").unwrap_or_else(|_| "dotnet".into());
    tool(&dotnet, |c| {
        c.arg("publish").arg(host.join("SaanruApp.csproj"))
            .args(["-c", "Release", "-r", "win-x64", "--no-self-contained", "-o"]).arg(&app);
    })?;
    let meta = format!(r#"{{"name":{},"id":{}}}"#, crate::json_str(&wish.name), crate::json_str(&wish.app.id));
    write(&app.join("app.json"), meta)?;
    let folder = to.join("windows-x64");
    std::fs::create_dir_all(&folder).map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    Ok(vec![replace(&app, &folder.join(&wish.name))?])
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_bundle_names() {
        for name in ["AUX", "aux.txt", "Com1", "LPT³.note", "one?two", "trailing.", "note "] {
            assert!(!super::portable(name), "{name}");
        }
        for name in ["Notebook", "My Notes", "COM10", "auxiliary.txt", "Notes ✓", ".well-known"] {
            assert!(super::portable(name), "{name}");
        }
    }
}
