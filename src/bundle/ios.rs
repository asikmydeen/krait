//! An app for the iPhone and the iPad. In it is the program itself, which draws as it does in a window of a desktop. One for the simulator has a signature of this
//! machine, and one for a device gets that of a team from Xcode: only Xcode can ask Apple for certificates and profiles. It wants a project for that, which is written here
//! and in which nothing is left to compile.

use super::{build, icon_side, merge, plist, replace, resources, string_of, tool, write, Wish};
use crate::phone;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The folder for files of the program in an app, as `runtime/app.c` has it. Beside them would be names of the system.
const FILES: &str = "files";

pub(super) fn minimum<'a>(wish: &Wish<'a>) -> &'a str { wish.app.ios.minimum.as_deref().unwrap_or(phone::OLDEST) }

/// `Name.app` without a signature.
pub(super) fn app(wish: &Wish, entry: &Path, work: &Path, is_simulator: bool) -> Result<PathBuf, String> {
    if !cfg!(target_os = "macos") {
        return Err("a program for iOS needs Xcode, so it is bundled on a Mac".into());
    }
    let app = work.join(format!("{}.app", wish.name));
    std::fs::create_dir_all(&app).map_err(|e| format!("cannot make the folder {}: {e}", app.display()))?;
    build(wish, entry, &app.join(&wish.program), Some(if is_simulator { phone::SIMULATOR } else { phone::DEVICE }), "")?;
    resources(wish.manifest, &wish.app.resources, &app.join(FILES))?;
    let words = |all: &[&str]| format!("<array>{}</array>", all.iter().map(|w| string_of(w)).collect::<String>());
    let turned = ["Portrait", "LandscapeLeft", "LandscapeRight", "PortraitUpsideDown"].map(|t| format!("UIInterfaceOrientation{t}"));
    let turned: Vec<&str> = turned.iter().map(String::as_str).collect();
    let mut keys = vec![
        ("CADisableMinimumFrameDurationOnPhone", "<true/>".into()),
        ("CFBundleSupportedPlatforms", words(&[if is_simulator { "iPhoneSimulator" } else { "iPhoneOS" }])),
        ("LSRequiresIPhoneOS", "<true/>".into()),
        ("MinimumOSVersion", string_of(minimum(wish))),
        ("UIApplicationSceneManifest", "<dict><key>UIApplicationSupportsMultipleScenes</key><false/></dict>".into()),
        ("UIApplicationSupportsIndirectInputEvents", "<true/>".into()),
        ("UIDeviceFamily", "<array><integer>1</integer><integer>2</integer></array>".into()),
        ("UILaunchScreen", "<dict/>".into()),
        ("UISupportedInterfaceOrientations", words(&turned[..3])),
        ("UISupportedInterfaceOrientations~ipad", words(&turned)),
    ];
    if !wish.app.opens.is_empty() {
        // The program gets the file itself, not a copy of it.
        keys.push(("LSSupportsOpeningDocumentsInPlace", "<true/>".into()));
    }
    let info = app.join("Info.plist");
    plist(wish, super::info(wish, keys), wish.app.ios.info.as_deref(), work, &info)?;
    if let Some(from) = wish.app.ios.icon.as_ref().or(wish.app.icon.as_ref()) {
        icon(&wish.manifest.dir.join(from), minimum(wish), is_simulator, work, &app)?;
        merge(&work.join("icon.plist"), &info)?;
    }
    plist(wish, PRIVACY.into(), wish.app.ios.privacy.as_deref(), work, &app.join("PrivacyInfo.xcprivacy"))?;
    Ok(app)
}

/// Apple wants a reason for some functions of the system that a program calls. Of these `runtime/files.c` has one: it looks how large files are and when they changed, those of the program and those that its user
/// has chosen. What the program does with what it learns of its user, only the one who writes it can say, with `privacy`.
const PRIVACY: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>NSPrivacyAccessedAPITypes</key><array><dict>
<key>NSPrivacyAccessedAPIType</key><string>NSPrivacyAccessedAPICategoryFileTimestamp</string>
<key>NSPrivacyAccessedAPITypeReasons</key><array><string>C617.1</string><string>3B52.1</string></array>
</dict></array></dict></plist>
"#;

/// All sizes of the icon, which Xcode puts into one file, and what Info.plist says of it in `icon.plist`. A phone cuts the corners itself and shows black where one can see through, so
/// that becomes white.
fn icon(from: &Path, minimum: &str, is_simulator: bool, work: &Path, app: &Path) -> Result<(), String> {
    icon_side(from)?;
    let all = work.join("Assets.xcassets");
    let own = all.join("AppIcon.appiconset");
    write(&all.join("Contents.json"), r#"{ "info": { "author": "xcode", "version": 1 } }"#)?;
    write(&own.join("Contents.json"), r#"{ "images": [{ "filename": "icon.png", "idiom": "universal", "platform": "ios", "size": "1024x1024" }], "info": { "author": "xcode", "version": 1 } }"#)?;
    // JPEG has no such places, and nothing else of the system takes them out.
    let flat = work.join("icon.jpg");
    tool("sips", |c| { c.args(["-s", "format", "jpeg", "-s", "formatOptions", "100", "-z", "1024", "1024", "--matchTo", "/System/Library/ColorSync/Profiles/sRGB Profile.icc"]).arg(from).arg("--out").arg(&flat); })?;
    tool("sips", |c| { c.args(["-s", "format", "png"]).arg(&flat).arg("--out").arg(own.join("icon.png")); })?;
    let platform = if is_simulator { "iphonesimulator" } else { "iphoneos" };
    tool("xcrun", |c| {
        c.args(["actool", "--compile"]).arg(app).args(["--platform", platform, "--minimum-deployment-target", minimum, "--app-icon", "AppIcon", "--target-device", "iphone", "--target-device", "ipad", "--output-partial-info-plist"])
            .arg(work.join("icon.plist")).arg(&all);
    }).map(drop)
}

fn sign(app: &Path) -> Result<(), String> { tool("codesign", |c| { c.args(["--force", "--sign", "-"]).arg(app); }).map(drop) }

/// Puts the app into this folder.
pub(super) fn simulator(wish: &Wish, entry: &Path, work: &Path, folder: &Path) -> Result<Vec<PathBuf>, String> {
    if wish.is_universal || wish.notarize.is_some() || wish.sign.is_some() {
        return Err("a program for the simulator has a signature of this Mac; leave out `--sign`, `--notarize` and `--universal`".into());
    }
    let app = app(wish, entry, work, true)?;
    sign(&app)?;
    std::fs::create_dir_all(folder).map_err(|e| format!("cannot make the folder {}: {e}", folder.display()))?;
    Ok(vec![replace(&app, &folder.join(format!("{}.app", wish.name)))?])
}

/// The teams that Xcode knows from the accounts in its settings, with their names.
fn teams(said: &str) -> Vec<(String, String)> {
    let value = |line: &str, key: &str| Some(line.trim().strip_prefix(key)?.trim_start().strip_prefix('=')?.trim().trim_end_matches(';').trim_matches('"').to_string());
    let mut found: Vec<(String, String)> = Vec::new();
    for l in said.lines() {
        if let Some(id) = value(l, "teamID") { if !found.iter().any(|(k, _)| *k == id) { found.push((id, String::new())); } }
        // It comes right after that, as the keys are in order.
        if let (Some(name), Some(last)) = (value(l, "teamName"), found.last_mut()) { if last.1.is_empty() { last.1 = name; } }
    }
    found
}

/// Who signs: the team that the project names, or else the only one that Xcode knows.
fn team(wish: &Wish) -> Result<String, String> {
    if let Some(t) = wish.sign.or(wish.app.ios.team.as_deref()) { return Ok(t.to_string()); }
    let said = ["IDEProvisioningTeamByIdentifier", "IDEProvisioningTeams"].iter().find_map(|key| tool("defaults", |c| { c.args(["read", "com.apple.dt.Xcode", key]); }).ok());
    match teams(&said.unwrap_or_default()).as_slice() {
        [one] => Ok(one.0.clone()),
        [] => Err("Apple has to know who signs a program for a phone, and Xcode has no account; add yours in the settings of Xcode under Apple Accounts".into()),
        all => {
            let all: Vec<String> = all.iter().map(|(id, name)| format!("`{id}` ({name})")).collect();
            Err(format!("Xcode has accounts of several teams: {}; name the one that signs with `team` in `[app.ios]` of saanru.toml", all.join(", ")))
        }
    }
}

/// Runs Xcode without its window. Of all that it says an error has a line of its own.
fn xcodebuild(make: impl FnOnce(&mut Command)) -> Result<(), String> {
    let mut c = Command::new("xcodebuild");
    make(&mut c);
    let out = c.stdin(Stdio::null()).output().map_err(|e| format!("cannot run `xcodebuild`: {e}"))?;
    if out.status.success() { return Ok(()); }
    let said = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Err(refused(&said))
}

fn refused(said: &str) -> String {
    let mut errors: Vec<String> = Vec::new();
    for l in said.lines() {
        let Some((_, error)) = l.split_once("error: ") else { continue };
        let error = error.split(" (in target ").next().unwrap_or_default().trim().to_string();
        if !errors.contains(&error) { errors.push(error); }
    }
    if errors.is_empty() {
        let last: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
        return format!("Xcode cannot sign it:\n{}", last[last.len().saturating_sub(12)..].join("\n"));
    }
    let has_no_account = errors.iter().any(|e| e.contains("Account"));
    let hint = if has_no_account { "\nadd your Apple account in the settings of Xcode under Apple Accounts, or look there whether it is still signed in" } else { "" };
    format!("Xcode cannot sign it: {}{hint}", errors.join("\n"))
}

/// A project of Xcode around `app`, and its one target. What is in there is copied as it is. Only Info.plist goes through Xcode, which writes into it with what it was made: Apple asks for that.
fn project(wish: &Wish, app: &Path, work: &Path, team: &str) -> Result<PathBuf, String> {
    let quoted = |t: &str| format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\""));
    let whole = |p: &Path| p.canonicalize().map(|p| quoted(&p.to_string_lossy())).map_err(|e| format!("cannot read {}: {e}", p.display()));
    let id = |n: usize| format!("{n:024X}");
    let (mut parts, mut refs, mut copied) = (String::new(), String::new(), String::new());
    let all = std::fs::read_dir(app).map_err(|e| format!("cannot read {}: {e}", app.display()))?;
    let mut all: Vec<PathBuf> = all.flatten().map(|e| e.path()).filter(|p| !p.ends_with("Info.plist")).collect();
    all.sort();
    for (i, path) in all.iter().enumerate() {
        let (file, use_of) = (id(100 + 2 * i), id(101 + 2 * i));
        let kind = if path.is_dir() { "folder" } else { "file" };
        parts += &format!("{file} = {{isa = PBXFileReference; lastKnownFileType = {kind}; path = {}; sourceTree = \"<absolute>\"; }};\n{use_of} = {{isa = PBXBuildFile; fileRef = {file}; }};\n", whole(path)?);
        refs += &format!("{file}, ");
        copied += &format!("{use_of}, ");
    }
    let mut settings = vec![
        ("CODE_SIGN_STYLE", "Automatic".to_string()), ("COPY_PHASE_STRIP", "NO".into()), ("DEVELOPMENT_TEAM", team.into()), ("EXECUTABLE_NAME", quoted(&wish.program)), ("GENERATE_INFOPLIST_FILE", "NO".into()),
        ("INFOPLIST_FILE", whole(&app.join("Info.plist"))?), ("IPHONEOS_DEPLOYMENT_TARGET", minimum(wish).into()), ("PRODUCT_BUNDLE_IDENTIFIER", quoted(&wish.app.id)), ("PRODUCT_NAME", quoted(&wish.name)),
        ("SDKROOT", "iphoneos".into()), ("SKIP_INSTALL", "NO".into()), ("STRIP_INSTALLED_PRODUCT", "NO".into()), ("TARGETED_DEVICE_FAMILY", "\"1,2\"".into()),
    ];
    if let Some(own) = &wish.app.ios.entitlements { settings.push(("CODE_SIGN_ENTITLEMENTS", whole(&wish.manifest.dir.join(own))?)); }
    let settings: String = settings.iter().map(|(k, v)| format!("{k} = {v}; ")).collect();
    let name = quoted(&wish.name);
    let text = format!("// !$*UTF8*$!
{{ archiveVersion = 1; classes = {{ }}; objectVersion = 56; rootObject = {P}; objects = {{
{P} = {{isa = PBXProject; buildConfigurationList = {PL}; compatibilityVersion = \"Xcode 14.0\"; mainGroup = {G}; projectDirPath = \"\"; targets = ({T}, ); }};
{G} = {{isa = PBXGroup; children = ({refs}{A}, ); sourceTree = \"<group>\"; }};
{T} = {{isa = PBXNativeTarget; buildConfigurationList = {TL}; buildPhases = ({C}, ); buildRules = (); dependencies = (); name = {name}; productName = {name}; productReference = {A}; productType = \"com.apple.product-type.application\"; }};
{A} = {{isa = PBXFileReference; explicitFileType = wrapper.application; path = {product}; sourceTree = BUILT_PRODUCTS_DIR; }};
{C} = {{isa = PBXCopyFilesBuildPhase; buildActionMask = 2147483647; dstPath = \"\"; dstSubfolderSpec = 1; files = ({copied}); runOnlyForDeploymentPostprocessing = 0; }};
{PL} = {{isa = XCConfigurationList; buildConfigurations = ({PC}, ); defaultConfigurationName = Release; }};
{PC} = {{isa = XCBuildConfiguration; name = Release; buildSettings = {{ }}; }};
{TL} = {{isa = XCConfigurationList; buildConfigurations = ({TC}, ); defaultConfigurationName = Release; }};
{TC} = {{isa = XCBuildConfiguration; name = Release; buildSettings = {{ {settings}}}; }};
{parts}}}; }}
", product = quoted(&format!("{}.app", wish.name)), P = id(1), G = id(2), T = id(3), A = id(4), C = id(5), PL = id(6), PC = id(7), TL = id(8), TC = id(9));
    let to = work.join("xcode").join(format!("{}.xcodeproj", wish.name));
    write(&to.join("project.pbxproj"), text)?;
    Ok(to)
}

/// What all calls of Xcode have in common.
fn with_project(c: &mut Command, wish: &Wish, project: &Path, work: &Path) {
    c.arg("-project").arg(project).args(["-scheme", &wish.name, "-configuration", "Release", "-allowProvisioningUpdates", "-derivedDataPath"]).arg(work.join("xcode/data"));
}

/// Puts an app into this folder that runs on the phone with this identifier, which Apple learns of.
pub(super) fn device(wish: &Wish, entry: &Path, work: &Path, folder: &Path, phone: &str) -> Result<Vec<PathBuf>, String> {
    let team = team(wish)?;
    let app = app(wish, entry, work, false)?;
    let project = project(wish, &app, work, &team)?;
    xcodebuild(|c| {
        with_project(c, wish, &project, work);
        c.args(["-allowProvisioningDeviceRegistration", "-destination", &format!("id={phone}"), "build"]);
    })?;
    let name = format!("{}.app", wish.name);
    Ok(vec![replace(&work.join("xcode/data/Build/Products/Release-iphoneos").join(&name), &folder.join(&name))?])
}

/// Makes `Name.ipa`, which TestFlight and the App Store take.
pub(super) fn store(wish: &Wish, entry: &Path, work: &Path, to: &Path) -> Result<Vec<PathBuf>, String> {
    if wish.is_universal || wish.notarize.is_some() {
        return Err("`--universal` and `--notarize` are for a Mac; leave them out with `--target ios`".into());
    }
    let team = team(wish)?;
    let app = app(wish, entry, work, false)?;
    let project = project(wish, &app, work, &team)?;
    let (archive, how, out) = (work.join("xcode/app.xcarchive"), work.join("xcode/how.plist"), work.join("xcode/out"));
    xcodebuild(|c| {
        with_project(c, wish, &project, work);
        c.args(["-destination", "generic/platform=iOS", "-archivePath"]).arg(&archive).arg("archive");
    })?;
    let keys = [("method", "app-store-connect"), ("destination", "export"), ("signingStyle", "automatic"), ("teamID", &team)];
    let keys: String = keys.iter().map(|(k, v)| format!("<key>{k}</key>{}", string_of(v))).collect();
    write(&how, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>{keys}<key>uploadSymbols</key><false/></dict></plist>\n"))?;
    xcodebuild(|c| { c.arg("-exportArchive").arg("-archivePath").arg(&archive).arg("-exportPath").arg(&out).arg("-exportOptionsPlist").arg(&how).arg("-allowProvisioningUpdates"); })?;
    let made = std::fs::read_dir(&out).ok().into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "ipa")).ok_or("Xcode made no .ipa")?;
    Ok(vec![replace(&made, &to.join(format!("{}.ipa", wish.name)))?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_signs() {
        let said = "{\n    \"A-B\" =     (\n                {\n            isFreeProvisioningTeam = 0;\n            teamID = A1B2C3D4E5;\n            teamName = \"My Company\";\n            teamType = Company;\n        },\n                {\n            isFreeProvisioningTeam = 1;\n            teamID = F6G7H8I9J0;\n            teamName = Robin;\n        }\n    );\n    C =     (\n                {\n            teamID = A1B2C3D4E5;\n            teamName = \"My Company\";\n        }\n    );\n}";
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(teams(said), [pair("A1B2C3D4E5", "My Company"), pair("F6G7H8I9J0", "Robin")]);
        assert_eq!(teams("{\n}"), []);
    }

    #[test]
    fn what_xcode_refuses() {
        let said = "Build\n/x/Notes.xcodeproj: error: No Accounts: Add a new account in Accounts settings. (in target 'Notes' from project 'Notes')\n/x/Notes.xcodeproj: error: No Accounts: Add a new account in Accounts settings. (in target 'Notes' from project 'Notes')\n** BUILD FAILED **\n";
        assert_eq!(refused(said), "Xcode cannot sign it: No Accounts: Add a new account in Accounts settings.\nadd your Apple account in the settings of Xcode under Apple Accounts, or look there whether it is still signed in");
        assert_eq!(refused("one\n\ntwo\n"), "Xcode cannot sign it:\none\ntwo");
    }
}
