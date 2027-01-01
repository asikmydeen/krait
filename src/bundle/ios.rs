//! An iOS simulator application containing the same Wasm, DOM and assets as a Saanru page.

use super::{build, escaped, replace, tool, write, Wish};
use std::path::{Path, PathBuf};

pub(super) fn simulator(wish: &Wish, entry: &Path, work: &Path, to: &Path) -> Result<Vec<PathBuf>, String> {
    if !cfg!(target_os = "macos") {
        return Err("building for the iOS simulator needs Xcode on macOS".into());
    }
    if wish.is_universal || wish.notarize.is_some() || wish.sign.is_some() {
        return Err("the iOS simulator uses a local signature; omit desktop signing and universal options".into());
    }
    let app = work.join(format!("{}.app", wish.name));
    build(wish, entry, &app.join("www"), Some("web"), "")?;
    let host = work.join("host.m");
    write(&host, include_str!("../../runtime/mobile/ios.m"))?;
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };
    let target = format!("{arch}-apple-ios27.0-simulator");
    tool("xcrun", |c| {
        c.args(["--sdk", "iphonesimulator", "clang", "-target", &target, "-Os", "-fobjc-arc"])
            .arg(&host).args(["-framework", "UIKit", "-framework", "CoreGraphics", "-framework", "WebKit", "-framework", "UniformTypeIdentifiers", "-o"])
            .arg(app.join("SaanruApp"));
    })?;
    // Apple's short version consists of numeric components. Package versions may include SemVer suffixes.
    let version = wish.version.split(&['-', '+'][..]).next().unwrap_or(&wish.version);
    let info = format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>SaanruApp</string>
<key>CFBundleIdentifier</key><string>{}</string>
<key>CFBundleName</key><string>{}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>{}</string>
<key>CFBundleVersion</key><string>1</string>
<key>MinimumOSVersion</key><string>27.0</string>
<key>CFBundleSupportedPlatforms</key><array><string>iPhoneSimulator</string></array>
<key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UILaunchScreen</key><dict/>
<key>UIApplicationSceneManifest</key><dict>
<key>UIApplicationSupportsMultipleScenes</key><false/>
<key>UISceneConfigurations</key><dict><key>UIWindowSceneSessionRoleApplication</key>
<array><dict><key>UISceneConfigurationName</key><string>Saanru</string>
<key>UISceneDelegateClassName</key><string>SaanruScene</string></dict></array></dict></dict>
</dict></plist>"#, escaped(&wish.app.id), escaped(&wish.name), escaped(version));
    write(&app.join("Info.plist"), info)?;
    tool("codesign", |c| { c.args(["--force", "--sign", "-"]).arg(&app); })?;
    let folder = to.join("ios-simulator");
    std::fs::create_dir_all(&folder).map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    Ok(vec![replace(&app, &folder.join(format!("{}.app", wish.name)))?])
}
