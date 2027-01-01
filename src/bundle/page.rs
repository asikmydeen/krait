//! Bundle a Saanru page as an installable, offline web app. Each scope and build gets its own cache.

use super::{build, copy_file, png_size, replace, write, Wish};
use std::path::{Path, PathBuf};

pub(super) fn make(wish: &Wish, entry: &Path, work: &Path, to: &Path) -> Result<Vec<PathBuf>, String> {
    if wish.is_universal || wish.sign.is_some() || wish.notarize.is_some() {
        return Err("web apps are served over HTTPS; omit desktop signing and universal options".into());
    }
    let page = work.join("site");
    build(wish, entry, &page, Some("web"), "")?;
    let own = page.join("saanru-install");
    if own.exists() { return Err("an app resource uses the reserved web app name `saanru-install`".into()); }
    std::fs::create_dir(&own).map_err(|e| format!("cannot create {}: {e}", own.display()))?;
    write(&own.join("icon-192.png"), include_bytes!("../../runtime/web_app/icon-192.png"))?;
    write(&own.join("icon-512.png"), include_bytes!("../../runtime/web_app/icon-512.png"))?;
    let mut icons = vec![
        r#"{"src":"saanru-install/icon-192.png","sizes":"192x192","type":"image/png"}"#.to_owned(),
        r#"{"src":"saanru-install/icon-512.png","sizes":"512x512","type":"image/png"}"#.to_owned(),
    ];
    if let Some(icon) = &wish.app.icon {
        copy_file(&wish.manifest.dir.join(icon), &own.join("app.png"))?;
        let bytes = std::fs::read(own.join("app.png")).map_err(|e| e.to_string())?;
        let (width, height) = png_size(&bytes).filter(|&(w, h)| w > 0 && h > 0)
            .ok_or("the web app icon must be a PNG image")?;
        icons.push(format!(r#"{{"src":"saanru-install/app.png","sizes":"{width}x{height}","type":"image/png"}}"#));
    }
    let name = crate::json_str(&wish.name);
    let manifest = format!(r#"{{"id":"./","name":{name},"short_name":{name},"start_url":"./","scope":"./","display":"standalone","icons":[{}]}}"#, icons.join(","));
    for reserved in ["manifest.webmanifest", "service-worker.js"] {
        if page.join(reserved).exists() { return Err(format!("an app resource uses the reserved web app name `{reserved}`")); }
    }
    write(&page.join("manifest.webmanifest"), manifest)?;
    write(&own.join("install.js"), include_str!("../../runtime/web_app/install.js"))?;
    let index = page.join("index.html");
    let html = std::fs::read_to_string(&index).map_err(|e| e.to_string())?;
    write(&index, html.replacen("<title>", "<link rel=\"manifest\" href=\"manifest.webmanifest\">\n<script src=\"saanru-install/install.js\" defer></script>\n<title>", 1))?;
    let mut assets = Vec::new();
    files(&page, &page, &mut assets)?;
    assets.sort();
    let urls = assets.iter().map(|(path, _)| crate::json_str(path)).collect::<Vec<_>>().join(",");
    let version = crate::web::mark(format!("{assets:?}").as_bytes());
    let worker = format!("const CACHE_VERSION = '{version}';\nconst ASSETS = [{urls}];\n{}", include_str!("../../runtime/web_app/service-worker.js"));
    write(&page.join("service-worker.js"), worker)?;
    Ok(vec![replace(&page, &to.join("web"))?])
}

fn files(base: &Path, dir: &Path, assets: &mut Vec<(String, String)>) -> Result<(), String> {
    for item in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = item.map_err(|e| e.to_string())?.path();
        if path.is_dir() { files(base, &path, assets)?; continue; }
        let relative = path.strip_prefix(base).unwrap();
        let mut url = String::new();
        for part in relative.iter() {
            if !url.is_empty() { url.push('/'); }
            let name = part.to_str().ok_or("web app assets must have UTF-8 names")?;
            for b in name.bytes() {
                if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { url.push(b as char); }
                else { url.push_str(&format!("%{b:02X}")); }
            }
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        assets.push((url, crate::web::mark(&bytes)));
    }
    Ok(())
}
