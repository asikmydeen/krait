//! `saanru bundle`: makes what users install of a program with a window. On macOS that is a signed `Name.app`, on
//! Linux a `.tar.gz` with an `install.sh`. What is in it comes from `[app]` in saanru.toml. The program itself is
//! what `saanru build` makes, and the tools of the system do the rest: `codesign`, `iconutil`, `tar`.

mod android;
mod ios;
mod page;
mod windows;

use crate::manifest::{string, Error, Manifest};
use crate::toml::{Table, Value};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

/// `[app]` of saanru.toml.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    pub id: String,
    /// What users see. Without it the name of the package.
    pub name: Option<String>,
    pub icon: Option<String>,
    pub category: Option<&'static Category>,
    /// Which of the builds of a version it is. Who hands out programs takes each only once.
    pub build: Option<String>,
    /// Endings of the files it opens, without the dot, and what comes before `:` in links.
    pub opens: Vec<String>,
    pub schemes: Vec<String>,
    /// Files and folders that come with it, relative to the manifest.
    pub resources: Vec<String>,
    pub macos: Own,
    pub ios: Own,
}

/// `[app.macos]` or `[app.ios]`, which only that system reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    /// The oldest system.
    pub minimum: Option<String>,
    /// Files with more keys for Info.plist and with entitlements.
    pub info: Option<String>,
    pub entitlements: Option<String>,
    /// Only for phones: a picture without see-through parts, who signs it, and a file with what it does with what it learns of its user.
    pub icon: Option<String>,
    pub team: Option<String>,
    pub privacy: Option<String>,
}

/// One word for what both systems call it.
#[derive(Debug, PartialEq)]
pub struct Category {
    word: &'static str,
    apple: &'static str,
    linux: &'static str,
}

const fn category(word: &'static str, apple: &'static str, linux: &'static str) -> Category {
    Category { word, apple, linux }
}

const CATEGORIES: [Category; 19] = [
    category("business", "business", "Office;"),
    category("development", "developer-tools", "Development;"),
    category("education", "education", "Education;"),
    category("entertainment", "entertainment", "AudioVideo;"),
    category("finance", "finance", "Office;Finance;"),
    category("game", "games", "Game;"),
    category("graphics", "graphics-design", "Graphics;"),
    category("health", "healthcare-fitness", "Utility;"),
    category("lifestyle", "lifestyle", "Utility;"),
    category("medical", "medical", "Science;"),
    category("music", "music", "AudioVideo;Audio;Player;"),
    category("news", "news", "Network;News;"),
    category("photography", "photography", "Graphics;Photography;"),
    category("productivity", "productivity", "Office;"),
    category("reference", "reference", "Education;"),
    category("social", "social-networking", "Network;Chat;"),
    category("travel", "travel", "Utility;"),
    category("utility", "utilities", "Utility;"),
    category("video", "video", "AudioVideo;Video;"),
];

/// Kinds of files that the systems know, as Linux and as Apple call them. Others get a kind of their own.
const KINDS: [(&str, &str, &str); 32] = [
    ("aac", "audio/aac", "public.aac-audio"), ("aiff", "audio/x-aiff", "public.aiff-audio"), ("csv", "text/csv", "public.comma-separated-values-text"),
    ("epub", "application/epub+zip", "org.idpf.epub-container"), ("flac", "audio/flac", "org.xiph.flac"), ("gif", "image/gif", "com.compuserve.gif"),
    ("html", "text/html", "public.html"), ("jpeg", "image/jpeg", "public.jpeg"), ("jpg", "image/jpeg", "public.jpeg"), ("json", "application/json", "public.json"),
    ("m3u", "audio/x-mpegurl", "public.m3u-playlist"), ("m4a", "audio/mp4", "com.apple.m4a-audio"), ("md", "text/markdown", "net.daringfireball.markdown"),
    ("mkv", "video/x-matroska", "org.matroska.mkv"), ("mov", "video/quicktime", "com.apple.quicktime-movie"), ("mp3", "audio/mpeg", "public.mp3"),
    ("mp4", "video/mp4", "public.mpeg-4"), ("ogg", "audio/ogg", "org.xiph.ogg-audio"), ("opus", "audio/ogg", "org.xiph.ogg-audio"), ("pdf", "application/pdf", "com.adobe.pdf"),
    ("png", "image/png", "public.png"), ("sql", "application/sql", "org.iso.sql"), ("svg", "image/svg+xml", "public.svg-image"), ("tiff", "image/tiff", "public.tiff"),
    ("toml", "application/toml", "public.toml"), ("txt", "text/plain", "public.plain-text"), ("wav", "audio/x-wav", "com.microsoft.waveform-audio"),
    ("webm", "video/webm", "org.webmproject.webm"), ("webp", "image/webp", "org.webmproject.webp"), ("xml", "application/xml", "public.xml"),
    ("yaml", "application/yaml", "public.yaml"), ("zip", "application/zip", "public.zip-archive"),
];

/// The first system whose windows can draw in step with the screen, see `runtime/window.m`.
const OLDEST_MAC: &str = "14.0";

/// Set for the compiler that `saanru bundle` starts: the program then has no paths of this machine in it.
const BUNDLING: &str = "SAANRU_BUNDLING";

/// Reads `[app]`. A key that is not known is an error: a typing mistake would only show on the
/// machine of a user.
pub fn app(table: &Table, line: usize) -> Result<App, Error> {
    let known = ["id", "name", "icon", "category", "build", "opens", "schemes", "resources", "macos", "ios"];
    only(table, &known, "app")?;
    let at = |key: &str| table.get(key).map_or(line, |e| e.line);
    let wrong = |key: &str, msg: String| Error { line: at(key), msg };
    let words = |key: &str, example: &str, fits: &dyn Fn(&str) -> bool| -> Result<Vec<String>, Error> {
        let Some(e) = table.get(key) else { return Ok(Vec::new()) };
        let invalid = || wrong(key, format!("`{key}` takes an array, as in `{key} = {example}`"));
        let Value::List(all) = &e.value else { return Err(invalid()) };
        all.iter().map(|v| v.text().filter(|t| fits(t)).map(str::to_string).ok_or_else(invalid)).collect()
    };
    let inside = |p: &str| !p.is_empty() && Path::new(p).components().all(|c| matches!(c, Component::Normal(_)));
    let part = |p: &str| !p.is_empty() && !p.starts_with('-') && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let id = string(table, "id")?.filter(|id| id.contains('.') && id.split('.').all(part));
    let id = id.ok_or_else(|| wrong("id", "`[app]` needs an `id` that no other program has: the name of your site backwards, as in `id = \"com.example.player\"`".into()))?;
    let name = string(table, "name")?;
    if name.as_deref().is_some_and(|n| !can_be_a_file(n)) {
        return Err(wrong("name", "`name` becomes the name of a file, so it cannot be empty, begin with a dot, or have `/` or `:` in it".into()));
    }
    let category = match string(table, "category")? {
        None => None,
        Some(word) => Some(CATEGORIES.iter().find(|c| c.word == word).ok_or_else(|| {
            let all: Vec<&str> = CATEGORIES.iter().map(|c| c.word).collect();
            wrong("category", format!("there is no category `{word}`; take one of {}", all.join(", ")))
        })?),
    };
    let icon = string(table, "icon")?;
    if icon.as_deref().is_some_and(|i| !inside(i)) {
        return Err(wrong("icon", "`icon` takes a file in this folder, as in `icon = \"assets/icon.png\"`".into()));
    }
    let build = string(table, "build")?;
    // The most that Google takes.
    if build.as_deref().is_some_and(|b| version(b).is_none_or(|v| v[0] == 0 || v[0] > 2_100_000_000) || b.contains('.') || b.starts_with('0')) {
        return Err(wrong("build", "`build` takes a whole number that grows with each build that you hand out, as in `build = 7`".into()));
    }
    let resources = words("resources", "[\"assets/covers\"]", &inside)?;
    for (i, r) in resources.iter().enumerate() {
        if let Some(other) = resources[..i].iter().find(|o| last(o) == last(r)) {
            return Err(wrong("resources", format!("`{other}` and `{r}` would both be `{}` in the program; rename one", last(r))));
        }
    }
    let ending = |e: &str| !e.is_empty() && e.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let scheme = |s: &str| s.starts_with(|c: char| c.is_ascii_lowercase()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+.-".contains(c));
    let mut found = App {
        id,
        name,
        icon,
        category,
        build,
        opens: words("opens", "[\"mp3\", \"flac\"]", &ending)?,
        schemes: words("schemes", "[\"player\"]", &scheme)?,
        resources,
        ..App::default()
    };
    for (system, title, oldest, to) in [("macos", "macOS", OLDEST_MAC, &mut found.macos), ("ios", "iOS", crate::phone::OLDEST, &mut found.ios)] {
        let Some(e) = table.get(system) else { continue };
        let own = e.value.table().ok_or_else(|| wrong(system, format!("`{system}` is a section; write `[app.{system}]`")))?;
        let is_phone = system == "ios";
        only(own, if is_phone { &["team", "icon", "minimum", "info", "entitlements", "privacy"] } else { &["minimum", "info", "entitlements"] }, &format!("app.{system}"))?;
        let wrong = |key: &str, msg: String| Error { line: own.get(key).map_or(0, |e| e.line), msg };
        to.minimum = string(own, "minimum")?;
        if let Some(v) = &to.minimum {
            let Some(version) = version(v) else { return Err(wrong("minimum", format!("`minimum` takes a version of {title}, as in `minimum = \"{oldest}\"`"))) };
            if is_phone && Some(version) < self::version(oldest) {
                return Err(wrong("minimum", format!("a program needs iOS {oldest} at least, so `minimum` cannot be {v}")));
            }
        }
        for (key, to) in [("info", &mut to.info), ("entitlements", &mut to.entitlements), ("privacy", &mut to.privacy)] {
            *to = string(own, key)?;
            if to.as_deref().is_some_and(|f| !inside(f)) {
                return Err(wrong(key, format!("`{key}` takes a file in this folder, as in `{key} = \"{system}/{key}.plist\"`")));
            }
        }
        to.icon = string(own, "icon")?;
        if to.icon.as_deref().is_some_and(|i| !inside(i)) {
            return Err(wrong("icon", "`icon` takes a file in this folder, as in `icon = \"assets/phone.png\"`".into()));
        }
        to.team = string(own, "team")?;
        if to.team.as_deref().is_some_and(|t| !ios::is_team(t)) {
            return Err(wrong("team", "`team` takes the ten letters and numbers that Apple has for who signs the program, as in `team = \"A1B2C3D4E5\"`; they are at developer.apple.com under Membership".into()));
        }
    }
    Ok(found)
}

/// Up to three numbers with dots between them.
pub fn version(text: &str) -> Option<[u32; 3]> {
    let mut found = [0; 3];
    if text.split('.').count() > 3 { return None; }
    for (to, n) in found.iter_mut().zip(text.split('.')) {
        *to = n.parse().ok().filter(|_| n.chars().all(|c| c.is_ascii_digit()))?;
    }
    Some(found)
}

fn only(table: &Table, known: &[&str], section: &str) -> Result<(), Error> {
    let Some(e) = table.entries.iter().find(|e| !known.contains(&e.key.as_str())) else { return Ok(()) };
    let meant = crate::suggest::closest(&e.key, known.iter().copied()).first().map(|k| format!("; did you mean `{k}`?"));
    Err(Error { line: e.line, msg: format!("`[{section}]` has no `{}`{}", e.key, meant.unwrap_or_else(|| format!("; it has {}", known.join(", ")))) })
}

fn can_be_a_file(name: &str) -> bool {
    !name.is_empty() && !name.starts_with(['.', '-']) && !name.contains(['/', ':', '\\']) && !name.contains(char::is_control)
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Tells `std::ui::app` who the program is and where its files are: in the project for one that is only
/// built or run, and beside the program for one in a bundle.
pub fn fill(program: &mut crate::ast::Program, file: &str) {
    use crate::ast::{ExprKind, Item, StmtKind};
    if !program.items.iter().any(|i| matches!(i, Item::Fn(f) if f.name.starts_with("std::ui::app::"))) {
        return;
    }
    let Some(m) = crate::manifest::find(Path::new(file)).and_then(|p| crate::manifest::load(&p).ok()) else { return };
    let Some(app) = &m.app else { return };
    let folder = if std::env::var_os(BUNDLING).is_some() { None } else { m.dir.canonicalize().ok() };
    let paths = app.resources.iter().map(|r| {
        // A page asks for them beside itself, and `saanru build --target web` puts them there.
        let place = if crate::web::is_on() { last(r).to_string() } else { folder.as_ref().map_or(String::new(), |f| f.join(r).display().to_string()) };
        format!("{}\n{place}\n", last(r))
    });
    let values = [("std::ui::app::id", app.id.clone()), ("std::ui::app::known", paths.collect())];
    for item in &mut program.items {
        let Item::Fn(f) = item else { continue };
        let Some((_, value)) = values.iter().find(|(name, _)| *name == f.name) else { continue };
        for s in &mut f.body.stmts {
            if let StmtKind::Give(e) | StmtKind::Return(Some(e)) | StmtKind::Expr(e) = &mut s.kind {
                e.kind = ExprKind::Str(value.clone());
            }
        }
    }
}

/// Validates the names before the compiler writes the Wasm or changes the destination.
pub fn page_resources(source: &str) -> Result<Option<Manifest>, String> {
    let Some(m) = crate::manifest::find(Path::new(source)) else { return Ok(None) };
    let m = crate::manifest::load(&m).map_err(|e| e.to_string())?;
    if let Some(app) = &m.app {
        for resource in &app.resources { crate::web::check_asset_name(Path::new(last(resource)))?; }
    }
    Ok(Some(m))
}

/// Puts the resources beside a page, under the names that `std::ui::app::resource` gives.
pub fn beside_a_page(m: &Manifest, folder: &Path) -> Result<(), String> {
    resources(m, m.app.as_ref().map_or(&[], |a| &a.resources), folder)
}

struct Wish<'a> {
    manifest: &'a Manifest,
    app: &'a App,
    /// What users see, and what the file of the program is called.
    name: String,
    program: String,
    version: String,
    sign: Option<&'a str>,
    notarize: Option<&'a str>,
    is_universal: bool,
    /// For the compiler, as they were given here.
    flags: Vec<&'a str>,
    cc_flags: Option<&'a str>,
}

impl<'a> Wish<'a> {
    fn new(line: &'a crate::flags::Line, manifest: &'a Manifest, app: &'a App, entry: &Path) -> Result<Wish<'a>, String> {
        let program = program(manifest, entry);
        // On a phone nobody sees this name, and Xcode takes `$(HOME)` in it for a variable.
        let is_phone = line.value("--target").is_some_and(|t| t.starts_with("ios"));
        let wish = Wish {
            name: app.name.clone().unwrap_or_else(|| program.clone()),
            program: if is_phone { program.replace(|c: char| !c.is_ascii_alphanumeric() && c != '_', "-").trim_matches('-').to_string() } else { program },
            version: manifest.version.clone().unwrap_or_else(|| "0.1.0".into()),
            sign: line.value("--sign"),
            notarize: line.value("--notarize"),
            is_universal: line.has("--universal"),
            flags: ["--json", "--no-check"].into_iter().filter(|f| line.has(f)).chain(line.values("--link").flat_map(|l| ["--link", l])).collect(),
            cc_flags: line.value("--cc-flags"),
            app,
            manifest,
        };
        if let Some(wrong) = [&wish.name, &wish.program].into_iter().find(|n| !can_be_a_file(n)) {
            return Err(format!("`{wrong}` cannot be the name of a file; give the program another one with `name` in `[app]`"));
        }
        Ok(wish)
    }

    /// The version as Apple takes it, in up to three numbers: `1.2.0-beta` is 1.2.0.
    fn numbers(&self) -> &str { self.version.split(['-', '+']).next().unwrap_or_default() }
}

/// What the program is called: as its package, or else as its file.
fn program(manifest: &Manifest, entry: &Path) -> String {
    manifest.name.clone().unwrap_or_else(|| entry.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
}

fn entry(line: &crate::flags::Line, manifest: &Manifest) -> PathBuf {
    line.files.first().filter(|f| !Path::new(f.as_str()).is_dir()).map_or_else(|| manifest.entry_path(), PathBuf::from)
}

/// An app for a phone that `saanru run` starts: its folder, the program in there, and its identifier.
pub struct ToRun { pub app: PathBuf, pub program: PathBuf, pub id: String }

/// Makes one in `work`, for the simulator or for the phone with this identifier. Nobody has to have written `[app]` for that.
pub fn to_run(line: &crate::flags::Line, phone: Option<&str>, work: &Path) -> Result<ToRun, String> {
    let from = line.files.first().map_or(Path::new("."), Path::new);
    let manifest = match crate::manifest::find(from) {
        Some(path) => crate::manifest::load_own(&path).map_err(|e| e.to_string())?,
        None if line.files.is_empty() => return Err("no input file and no saanru.toml found".into()),
        None => crate::manifest::parse("", &from.with_file_name(crate::manifest::MANIFEST_FILE)).map_err(|e| e.to_string())?,
    };
    let entry = entry(line, &manifest);
    let whole = entry.canonicalize().map_err(|e| format!("cannot read {}: {e}", entry.display()))?;
    let app = manifest.app.clone().unwrap_or_else(|| {
        // Each program has files of its own on a phone, and Apple gives an identifier to one team only. So two never have the same.
        let (name, own) = (program(&manifest, &entry).replace(|c: char| !c.is_ascii_alphanumeric(), "-"), crate::lock::sha256(whole.to_string_lossy().as_bytes()));
        App { id: format!("org.saanrulang.run.{name}-{}", &own[..8]), ..App::default() }
    });
    let wish = Wish::new(line, &manifest, &app, &entry)?;
    let made = phone.map_or_else(|| ios::simulator(&wish, &entry, work, work), |p| ios::device(&wish, &entry, work, p))?;
    Ok(ToRun { program: made.join(&wish.program), app: made, id: app.id.clone() })
}

/// Makes the bundle and gives its paths: the last one is what to hand out.
pub fn run(line: &crate::flags::Line) -> Result<Vec<PathBuf>, String> {
    let from = line.files.first().map_or(Path::new("."), Path::new);
    let path = crate::manifest::find(from).ok_or("there is no saanru.toml in this folder or above it; `saanru bundle` needs one with `[app]`")?;
    let manifest = crate::manifest::load_own(&path).map_err(|e| e.to_string())?;
    let app = manifest.app.as_ref().ok_or("saanru.toml says nothing about the program; add `[app]` with an `id`, as in `id = \"com.example.player\"`")?;
    let entry = entry(line, &manifest);
    let wish = Wish::new(line, &manifest, app, &entry)?;
    let to = Path::new(line.value("-o").unwrap_or("dist"));
    std::fs::create_dir_all(to).map_err(|e| format!("cannot make the folder {}: {e}", to.display()))?;
    // Until it is whole it is in a folder of its own, so a bundle from before stays when something fails.
    let work = to.join(format!(".bundle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir(&work).map_err(|e| format!("cannot make the folder {}: {e}", work.display()))?;
    let made = if let Some(target) = line.value("--target") {
        match target {
            "windows-x64" => windows::desktop(&wish, &entry, &work, to),
            "android" => android::apk(&wish, &entry, &work, to),
            "web" => page::make(&wish, &entry, &work, to),
            "ios-simulator" => ios::simulator(&wish, &entry, &work, &to.join("ios-simulator")).map(|made| vec![made]),
            "ios" => ios::store(&wish, &entry, &work, to),
            _ => Err(format!("unknown bundle target `{target}`; use `ios`, `ios-simulator`, `android`, `web`, `windows-x64` or omit `--target` for this desktop")),
        }
    } else if cfg!(target_os = "macos") {
        mac(&wish, &entry, &work, to)
    } else if cfg!(target_os = "linux") {
        linux(&wish, &entry, &work, to)
    } else {
        Err("`saanru bundle` works on macOS and Linux only so far".into())
    };
    let _ = std::fs::remove_dir_all(&work);
    made
}

/// Compiles the program with this compiler, as `saanru build` does.
fn build(wish: &Wish, entry: &Path, to: &Path, target: Option<&str>, link: &str) -> Result<(), String> {
    let own = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    // Errors that stop the program name this path, and it should not be one of this machine.
    let here = std::env::current_dir().and_then(|d| d.canonicalize()).ok();
    let near = here.and_then(|d| entry.canonicalize().ok()?.strip_prefix(d).ok().map(Path::to_path_buf));
    let mut saanru = Command::new(own);
    saanru.arg("build").arg(near.as_deref().unwrap_or(entry)).arg("-o").arg(to).env(BUNDLING, "1");
    if let Some(t) = target {
        saanru.args(["--target", t]);
    }
    saanru.args(&wish.flags);
    let flags = [link, wish.cc_flags.unwrap_or("")].join(" ");
    if !flags.trim().is_empty() {
        saanru.args(["--cc-flags", flags.trim()]);
    }
    // Clang takes one of them alone.
    let is_phone = target.is_some_and(crate::phone::is_target);
    let (variable, minimum) = if is_phone { ("IPHONEOS_DEPLOYMENT_TARGET", ios::minimum(wish)) } else { ("MACOSX_DEPLOYMENT_TARGET", wish.app.macos.minimum.as_deref().unwrap_or(OLDEST_MAC)) };
    if is_phone {
        saanru.env_remove("MACOSX_DEPLOYMENT_TARGET");
    }
    if cfg!(target_os = "macos") && std::env::var_os(variable).is_none() {
        saanru.env(variable, minimum);
    }
    let out = saanru.output().map_err(|e| format!("cannot run this compiler again: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    // Its messages say all there is to say. Those of a program that does not compile are complete.
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Err(said.strip_prefix("error: ").unwrap_or(&said).trim_end().to_string())
}

/// Runs a tool of the system and gives what it prints.
fn tool(name: &str, make: impl FnOnce(&mut Command)) -> Result<String, String> {
    let mut c = Command::new(name);
    make(&mut c);
    let out = c.output().map_err(|e| format!("cannot run `{name}`: {e}"))?;
    let said = |b: &[u8]| String::from_utf8_lossy(b).trim_end().to_string();
    if !out.status.success() {
        return Err(format!("`{name}` failed with {}\n{}\n{}", out.status, said(&out.stdout), said(&out.stderr)).trim_end().to_string());
    }
    Ok(said(&out.stdout))
}

fn write(path: &Path, text: impl AsRef<[u8]>) -> Result<(), String> {
    let folder = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    folder.and_then(|()| std::fs::write(path, text)).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    let folder = to.parent().map_or(Ok(()), std::fs::create_dir_all);
    folder.and_then(|()| std::fs::copy(from, to)).map(drop).map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))
}

fn resources(m: &Manifest, all: &[String], to: &Path) -> Result<(), String> {
    for r in all {
        let from = m.dir.join(r);
        if !from.exists() {
            return Err(format!("`resources` in `[app]` names `{r}`, and there is no such file or folder in {}", m.dir.display()));
        }
        copy_all(&from, &to.join(last(r)))?;
    }
    Ok(())
}

/// A file or a folder with all that is in it. A link to a file becomes that file: the bundle goes to
/// machines where the link leads nowhere.
fn copy_all(from: &Path, to: &Path) -> Result<(), String> {
    if !from.is_dir() {
        return copy_file(from, to);
    }
    let unreadable = |e: std::io::Error| format!("cannot read {}: {e}", from.display());
    std::fs::create_dir_all(to).map_err(|e| format!("cannot make the folder {}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        if entry.file_name() == ".DS_Store" {
            continue;
        }
        let link = entry.file_type().map_err(unreadable)?.is_symlink();
        if link && entry.path().is_dir() {
            return Err(format!("{} is a link to a folder; put the folder itself there", entry.path().display()));
        }
        copy_all(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

/// Replaces what an earlier run left at `to`.
fn replace(from: &Path, to: &Path) -> Result<PathBuf, String> {
    let gone = if to.is_dir() { std::fs::remove_dir_all(to) } else if to.exists() { std::fs::remove_file(to) } else { Ok(()) };
    gone.and_then(|()| std::fs::rename(from, to)).map_err(|e| format!("cannot replace {}: {e}", to.display()))?;
    Ok(to.to_path_buf())
}

/// Width and height of a PNG, from its first bytes.
fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    let number = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") || data.get(12..16)? != b"IHDR" {
        return None;
    }
    Some((number(16)?, number(20)?))
}

/// The side of the icon, which has to be a square.
fn icon_side(path: &Path) -> Result<u32, String> {
    let data = std::fs::read(path).map_err(|e| format!("cannot read the icon {}: {e}", path.display()))?;
    match png_size(&data) {
        Some((w, h)) if w == h && w >= 512 => Ok(w),
        Some((w, h)) => Err(format!("the icon {} has {w} x {h} pixels; it has to be a square of 1024, or at least 512", path.display())),
        None => Err(format!("the icon {} is no PNG", path.display())),
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn string_of(text: &str) -> String { format!("<string>{}</string>", escaped(text)) }

/// What Info.plist says: what both systems ask for, and `more`.
fn info(wish: &Wish, is_phone: bool, more: Vec<(&str, String)>) -> String {
    let (app, string) = (wish.app, string_of);
    let list = |all: &[String]| format!("<array>{}</array>", all.iter().map(|t| string(t)).collect::<String>());
    let mut keys = vec![
        ("CFBundleDevelopmentRegion", string("en")),
        ("CFBundleDisplayName", string(&wish.name)),
        ("CFBundleExecutable", string(&wish.program)),
        ("CFBundleIdentifier", string(&app.id)),
        ("CFBundleInfoDictionaryVersion", string("6.0")),
        ("CFBundleName", string(&wish.name)),
        ("CFBundlePackageType", string("APPL")),
        ("CFBundleShortVersionString", string(wish.numbers())),
        ("CFBundleVersion", string(app.build.as_deref().unwrap_or(wish.numbers()))),
    ];
    keys.extend(more);
    if let Some(c) = app.category {
        keys.push(("LSApplicationCategoryType", string(&format!("public.app-category.{}", c.apple))));
    }
    if !app.opens.is_empty() {
        let (key, all) = if is_phone { ("LSItemContentTypes", ios::kinds(wish)) } else { ("CFBundleTypeExtensions", app.opens.clone()) };
        let kind = format!(
            "<array><dict><key>CFBundleTypeName</key>{}<key>CFBundleTypeRole</key><string>Viewer</string><key>LSHandlerRank</key><string>Alternate</string><key>{key}</key>{}</dict></array>",
            string(&format!("File of {}", wish.name)), list(&all)
        );
        keys.push(("CFBundleDocumentTypes", kind));
    }
    if !app.schemes.is_empty() {
        let kind = format!("<array><dict><key>CFBundleURLName</key>{}<key>CFBundleURLSchemes</key>{}</dict></array>", string(&app.id), list(&app.schemes));
        keys.push(("CFBundleURLTypes", kind));
    }
    let body: String = keys.iter().map(|(k, v)| format!("\t<key>{k}</key>\n\t{v}\n")).collect();
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n{body}</dict>\n</plist>\n")
}

fn mac(wish: &Wish, entry: &Path, work: &Path, to: &Path) -> Result<Vec<PathBuf>, String> {
    if wish.notarize.is_some() && wish.sign.is_none_or(|s| s == "-") {
        return Err("Apple only takes what is signed; add `--sign \"Developer ID Application: ...\"`".into());
    }
    let app = work.join(format!("{}.app", wish.name));
    let inside = app.join("Contents");
    let program = inside.join("MacOS").join(&wish.program);
    std::fs::create_dir_all(inside.join("MacOS")).map_err(|e| format!("cannot make the folder {}: {e}", inside.display()))?;
    // Room for the longer paths that `libraries` may write.
    let link = "-Wl,-headerpad_max_install_names";
    if wish.is_universal {
        let parts = [("arm64", "aarch64-apple-darwin"), ("x86_64", "x86_64-apple-darwin")].map(|(arch, target)| (work.join(arch), target));
        for (part, target) in &parts {
            build(wish, entry, part, Some(target), link)?;
        }
        tool("lipo", |c| { c.arg("-create").args(parts.iter().map(|(p, _)| p)).arg("-output").arg(&program); })?;
    } else {
        build(wish, entry, &program, None, link)?;
    }
    let copied = libraries(&program, &inside.join("Frameworks"), wish.is_universal)?;
    let own = inside.join("Resources");
    resources(wish.manifest, &wish.app.resources, &own)?;
    if let Some(icon) = &wish.app.icon {
        icns(&wish.manifest.dir.join(icon), work, &own.join("AppIcon.icns"))?;
    }
    let mut keys = vec![
        ("LSMinimumSystemVersion", string_of(wish.app.macos.minimum.as_deref().unwrap_or(OLDEST_MAC))),
        ("NSHighResolutionCapable", "<true/>".into()),
        ("NSPrincipalClass", string_of("NSApplication")),
        ("NSSupportsAutomaticGraphicsSwitching", "<true/>".into()),
    ];
    if wish.app.icon.is_some() {
        keys.push(("CFBundleIconFile", string_of("AppIcon")));
    }
    plist(wish, info(wish, false, keys), wish.app.macos.info.as_deref(), work, &inside.join("Info.plist"))?;
    // From the inside out, since a signature covers those of what is in it.
    let who = wish.sign.unwrap_or("-");
    let sign = |path: &Path, whole: bool| {
        tool("codesign", |c| {
            c.args(["--force", "--sign", who]);
            if who != "-" {
                c.args(["--options", "runtime", "--timestamp"]);
            }
            if let Some(e) = wish.app.macos.entitlements.as_ref().filter(|_| whole) {
                c.arg("--entitlements").arg(wish.manifest.dir.join(e));
            }
            c.arg(path);
        })
    };
    for lib in &copied {
        sign(lib, false)?;
    }
    sign(&app, true)?;
    tool("codesign", |c| { c.args(["--verify", "--strict", "--deep"]).arg(&app); })?;
    if let Some(profile) = wish.notarize {
        let zip = work.join("app.zip");
        tool("ditto", |c| { c.args(["-c", "-k", "--keepParent"]).arg(&app).arg(&zip); })?;
        let said = tool("xcrun", |c| { c.args(["notarytool", "submit"]).arg(&zip).args(["--keychain-profile", profile, "--wait"]); })?;
        // It ends with status 0 for what Apple refuses, too.
        if !said.lines().any(|l| l.trim() == "status: Accepted") {
            return Err(format!("Apple did not take it:\n{said}\n`xcrun notarytool log ID --keychain-profile {profile}` says why"));
        }
        tool("xcrun", |c| { c.args(["stapler", "staple"]).arg(&app); })?;
    }
    Ok(vec![replace(&app, &to.join(app.file_name().unwrap_or_default()))?])
}

/// Writes Info.plist, with the keys of the project in `more`.
fn plist(wish: &Wish, text: String, more: Option<&str>, work: &Path, to: &Path) -> Result<(), String> {
    write(to, text)?;
    if let Some(more) = more {
        // What the project says comes first: merging leaves the keys that are there.
        let own = work.join("own.plist");
        copy_file(to, &own)?;
        copy_file(&wish.manifest.dir.join(more), to)?;
        tool("plutil", |c| { c.args(["-convert", "xml1"]).arg(to); })?;
        merge(&own, to)?;
    }
    tool("plutil", |c| { c.arg("-lint").arg(to); }).map(drop)
}

/// Adds the keys of one file that the other one does not have.
fn merge(from: &Path, to: &Path) -> Result<(), String> {
    let to = to.canonicalize().map_err(|e| format!("cannot read {}: {e}", to.display()))?;
    // This is a language of its own, in which a path with a space would be two words.
    tool("/usr/libexec/PlistBuddy", |c| { c.current_dir(from.parent().unwrap_or(from)).arg("-c").arg(format!("Merge {}", last(&from.to_string_lossy()))).arg(to); }).map(drop)
}

/// Makes an icon of all sizes that the Finder and the Dock ask for.
fn icns(from: &Path, work: &Path, to: &Path) -> Result<(), String> {
    if from.extension().is_some_and(|e| e == "icns") {
        return copy_file(from, to);
    }
    let side = icon_side(from)?;
    let set = work.join("AppIcon.iconset");
    std::fs::create_dir_all(&set).and_then(|()| std::fs::create_dir_all(to.parent().unwrap_or(work))).map_err(|e| format!("cannot make the folder {}: {e}", set.display()))?;
    for points in [16u32, 32, 128, 256, 512] {
        for (scale, end) in [(1, ""), (2, "@2x")] {
            let size = (points * scale).to_string();
            if points * scale <= side {
                let file = set.join(format!("icon_{points}x{points}{end}.png"));
                tool("sips", |c| { c.args(["-s", "format", "png", "-z", &size, &size]).arg(from).arg("--out").arg(&file); })?;
            }
        }
    }
    tool("iconutil", |c| { c.args(["-c", "icns", "-o"]).arg(to).arg(&set); }).map(drop)
}

/// Copies the libraries that are not of the system into `folder`, with those that they need, and lets all of them
/// look for each other there.
fn libraries(program: &Path, folder: &Path, both: bool) -> Result<Vec<PathBuf>, String> {
    // What was copied, and where it came from.
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut todo = vec![(program.to_path_buf(), program.to_path_buf())];
    while let Some((file, origin)) = todo.pop() {
        let mut changes: Vec<String> = Vec::new();
        for name in needed(&origin)? {
            if name.starts_with("/usr/lib/") || name.starts_with("/System/") || (file != program && last(&name) == origin.file_name().unwrap_or_default().to_string_lossy()) {
                continue;
            }
            let from = found(&name, &origin, program)?;
            if name.contains(".framework/") {
                return Err(format!("the program uses `{name}`, a framework that is not of the system; link a library of it instead, or copy it into the bundle and sign that yourself"));
            }
            let to = folder.join(last(&name));
            if !done.iter().any(|(t, _)| *t == to) {
                if both && !tool("lipo", |c| { c.arg("-archs").arg(&from); })?.contains("x86_64 arm64") {
                    return Err(format!("{} is not for both processors, so `--universal` cannot take it", from.display()));
                }
                copy_file(&from, &to)?;
                writable(&to)?;
                done.push((to.clone(), from.clone()));
                todo.push((to, from));
            }
            changes.extend(["-change".to_string(), name.clone(), format!("@rpath/{}", last(&name))]);
        }
        if file != program {
            changes.extend(["-id".to_string(), format!("@rpath/{}", last(&file.to_string_lossy()))]);
        } else if !changes.is_empty() {
            changes.extend(["-add_rpath".to_string(), "@executable_path/../Frameworks".to_string()]);
        }
        if !changes.is_empty() {
            tool("install_name_tool", |c| { c.args(&changes).arg(&file); })?;
        }
    }
    Ok(done.into_iter().map(|(to, _)| to).collect())
}

#[cfg(unix)]
fn writable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("cannot change {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn writable(_: &Path) -> Result<(), String> {
    Ok(())
}

/// The libraries that a file is linked with, as it names them.
fn needed(file: &Path) -> Result<Vec<String>, String> {
    let said = tool("otool", |c| { c.arg("-L").arg(file); })?;
    // One line for each, and one for each processor that has no ` (compatibility version ..)`.
    let mut all: Vec<String> = said.lines().filter_map(|l| Some(l.strip_prefix('\t')?.split(" (compatibility").next()?.to_string())).collect();
    all.sort();
    all.dedup();
    Ok(all)
}

/// Where the library is that `of` names like this.
fn found(name: &str, of: &Path, program: &Path) -> Result<PathBuf, String> {
    let here = |path: &str, base: &Path| -> PathBuf {
        let folder = base.parent().unwrap_or(Path::new("."));
        match path.strip_prefix("@loader_path/").map(|p| folder.join(p)).or_else(|| path.strip_prefix("@executable_path/").map(|p| program.parent().unwrap_or(folder).join(p))) {
            Some(p) => p,
            None => PathBuf::from(path),
        }
    };
    let mut places = vec![here(name, of)];
    if let Some(rest) = name.strip_prefix("@rpath/") {
        let said = tool("otool", |c| { c.arg("-l").arg(of); })?;
        let lines: Vec<&str> = said.lines().map(str::trim).collect();
        let paths = lines.windows(3).filter(|w| w[0] == "cmd LC_RPATH").filter_map(|w| w[2].strip_prefix("path ")?.split(" (offset").next());
        // Libraries of one package lie side by side.
        places = paths.map(|p| here(p, of).join(rest)).chain([of.canonicalize().unwrap_or_else(|_| of.to_path_buf()).with_file_name(rest)]).collect();
    }
    places.into_iter().find(|p| p.is_file()).ok_or_else(|| format!("{} needs the library `{name}`, which is not there", of.display()))
}

fn linux(wish: &Wish, entry: &Path, work: &Path, to: &Path) -> Result<Vec<PathBuf>, String> {
    for flag in [wish.sign.map(|_| "--sign"), wish.notarize.map(|_| "--notarize"), wish.is_universal.then_some("--universal")].into_iter().flatten() {
        return Err(format!("`{flag}` is for macOS; leave it out"));
    }
    let app = wish.app;
    let whole = format!("{}-{}-linux-{}", wish.program, wish.version, std::env::consts::ARCH);
    let root = work.join(&whole);
    let share = root.join("share");
    std::fs::create_dir_all(root.join("bin")).map_err(|e| format!("cannot make the folder {}: {e}", root.display()))?;
    build(wish, entry, &root.join("bin").join(&wish.program), None, "")?;
    resources(wish.manifest, &app.resources, &share.join(&app.id))?;
    if let Some(icon) = &app.icon {
        let from = wish.manifest.dir.join(icon);
        let (folder, end) = if icon.ends_with(".svg") {
            ("scalable".to_string(), "svg")
        } else {
            // The sizes that the theme has. A desktop makes others of the closest one.
            match icon_side(&from)? {
                1024 => ("512x512@2".to_string(), "png"),
                512 => ("512x512".to_string(), "png"),
                side => return Err(format!("the icon {icon} has {side} pixels on each side; Linux takes 512 or 1024, or an SVG")),
            }
        };
        copy_file(&from, &share.join("icons/hicolor").join(folder).join("apps").join(format!("{}.{end}", app.id)))?;
    }
    write(&share.join("applications").join(format!("{}.desktop", app.id)), desktop(wish))?;
    if let Some(kinds) = own_kinds(wish) {
        write(&share.join("mime/packages").join(format!("{}.xml", app.id)), kinds)?;
    }
    let install = root.join("install.sh");
    write(&install, INSTALL.replace("@NAME@", &wish.program).replace("@ID@", &app.id))?;
    writable(&install)?;
    let pack = format!("{whole}.tar.gz");
    tool("tar", |c| { c.arg("-C").arg(work).args(["--owner=0", "--group=0", "-czf"]).arg(work.join(&pack)).arg(&whole); })?;
    Ok(vec![replace(&root, &to.join(&whole))?, replace(&work.join(&pack), &to.join(&pack))?])
}

/// What kind of file one with this ending is for Linux.
fn kind_of(wish: &Wish, ending: &str) -> String {
    KINDS.iter().find(|(e, ..)| *e == ending).map_or_else(|| format!("application/x-{}-{ending}", wish.program.to_lowercase().replace(' ', "-")), |(_, kind, _)| kind.to_string())
}

fn desktop(wish: &Wish) -> String {
    let app = wish.app;
    let kinds: String = app.opens.iter().map(|e| kind_of(wish, e) + ";").chain(app.schemes.iter().map(|s| format!("x-scheme-handler/{s};"))).collect();
    let mut text = format!("[Desktop Entry]\nType=Application\nVersion=1.5\nName={}\n", wish.name);
    if let Some(d) = wish.manifest.description.as_ref().filter(|d| !d.contains('\n')) {
        text += &format!("Comment={}\n", d.replace('\\', "\\\\"));
    }
    text += &format!("Exec={} %U\nIcon={}\nTerminal=false\nStartupWMClass={}\n", quoted(&wish.program), app.id, app.id);
    if let Some(c) = app.category {
        text += &format!("Categories={}\n", c.linux);
    }
    if !kinds.is_empty() {
        text += &format!("MimeType={kinds}\n");
    }
    text
}

/// A word of the line `Exec`, where a few characters have to be in quotes.
fn quoted(word: &str) -> String {
    let plain = word.chars().all(|c| c.is_alphanumeric() || "-_.+".contains(c));
    if plain { word.to_string() } else { format!("\"{}\"", word.replace('\\', "\\\\\\\\").replace('"', "\\\\\"").replace('`', "\\\\`").replace('$', "\\\\$")) }
}

/// The kinds of files that Linux does not know yet.
fn own_kinds(wish: &Wish) -> Option<String> {
    let own: Vec<&String> = wish.app.opens.iter().filter(|e| KINDS.iter().all(|(k, ..)| k != e)).collect();
    if own.is_empty() {
        return None;
    }
    let kinds: String = own.iter().map(|e| {
        format!("  <mime-type type=\"{}\">\n    <comment>File of {}</comment>\n    <glob pattern=\"*.{e}\"/>\n  </mime-type>\n", kind_of(wish, e), escaped(&wish.name))
    }).collect();
    Some(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\">\n{kinds}</mime-info>\n"))
}

/// Puts the folder where a desktop looks for programs, for one user or with `PREFIX` for all.
const INSTALL: &str = r#"#!/bin/sh
# Installs @NAME@ for you: ./install.sh
# For all users: sudo PREFIX=/usr/local ./install.sh
# And takes it away again: ./install.sh --remove
set -eu
here=$(cd "$(dirname "$0")" && pwd)
to=${PREFIX:-$HOME/.local}
if [ "${1:-}" = --remove ]; then
    (cd "$here" && find bin share -type f) | while IFS= read -r f; do rm -f "$to/$f"; done
    rm -rf "$to/share/@ID@"
else
    mkdir -p "$to/bin"
    # In place of one that may be running.
    rm -f "$to/bin/@NAME@"
    rm -rf "$to/share/@ID@"
    (cd "$here" && tar cf - bin share) | (cd "$to" && tar xf -)
    # A desktop may not have this folder in its PATH.
    entry="$to/share/applications/@ID@.desktop"
    sed "s|^Exec=.*|Exec=\"$to/bin/@NAME@\" %U|" "$here/share/applications/@ID@.desktop" >"$entry"
fi
tell() { if command -v "$1" >/dev/null 2>&1; then "$@" >/dev/null 2>&1 || true; fi; }
tell update-desktop-database "$to/share/applications"
tell update-mime-database "$to/share/mime"
tell gtk-update-icon-cache -qtf "$to/share/icons/hicolor"
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<App, String> {
        crate::manifest::parse(text, Path::new("p/saanru.toml")).map_err(|e| e.to_string()).map(|m| m.app.unwrap())
    }

    #[test]
    fn app_of_a_manifest() {
        let app = read("[app]\nid = \"com.example.a-b\"\nname = \"Ä & B\"\ncategory = \"music\"\nbuild = 7\nopens = [\"mp3\"]\nschemes = [\"a+b\"]\nresources = [\"assets/covers\", \"LICENSE\"]\n[app.macos]\nminimum = \"15\"\n").unwrap();
        assert_eq!((app.id.as_str(), app.name.as_deref(), app.category.unwrap().apple, app.build.as_deref(), app.macos.minimum.as_deref()), ("com.example.a-b", Some("Ä & B"), "music", Some("7"), Some("15")));
        for (text, line, wrong) in [
            ("[app]\nname = \"A\"", 1, "`[app]` needs an `id`"),
            ("[app]\nid = \"player\"", 2, "`[app]` needs an `id`"),
            ("[app]\nid = \"a.b/c\"", 2, "`[app]` needs an `id`"),
            ("[app]\nid = \"a.b\"\nnmae = \"A\"", 3, "`[app]` has no `nmae`; did you mean `name`?"),
            ("[app]\nid = \"a.b\"\nname = \"A/B\"", 3, "`name` becomes the name of a file"),
            ("[app]\nid = \"a.b\"\ncategory = \"musik\"", 3, "there is no category `musik`; take one of business"),
            ("[app]\nid = \"a.b\"\nbuild = 0", 3, "`build` takes a whole number"),
            ("[app]\nid = \"a.b\"\nbuild = \"1.2\"", 3, "`build` takes a whole number"),
            ("[app]\nid = \"a.b\"\nbuild = 2100000001", 3, "`build` takes a whole number"),
            ("[app]\nid = \"a.b\"\nopens = [\".mp3\"]", 3, "`opens` takes an array"),
            ("[app]\nid = \"a.b\"\nresources = [\"../x\"]", 3, "`resources` takes an array"),
            ("[app]\nid = \"a.b\"\nresources = [\"a/x\", \"b/x\"]", 3, "`a/x` and `b/x` would both be `x`"),
            ("[app]\nid = \"a.b\"\n[app.macos]\nminimum = \"new\"", 4, "`minimum` takes a version"),
            ("[app]\nid = \"a.b\"\n[app.macos]\nplist = \"a\"", 4, "`[app.macos]` has no `plist`"),
            ("[app]\nid = \"a.b\"\n[app.ios]\nminimum = \"16.0\"", 4, "a program needs iOS 17.4 at least"),
            ("[app]\nid = \"a.b\"\n[app.ios]\nteam = \"me\"", 4, "`team` takes the ten letters and numbers"),
            ("[app]\nid = \"a.b\"\n[app.macos]\nteam = \"A1B2C3D4E5\"", 4, "`[app.macos]` has no `team`"),
        ] {
            let got = read(text).unwrap_err();
            assert!(got.starts_with(&format!("saanru.toml:{line}: {wrong}")), "{text}\n{got}");
        }
    }

    #[test]
    fn names_with_signs_in_the_files_of_a_desktop() {
        assert_eq!(quoted("player"), "player");
        assert_eq!(quoted("my player"), "\"my player\"");
        assert_eq!(quoted("a$b"), "\"a\\\\$b\"");
        assert_eq!(escaped("a<b & c"), "a&lt;b &amp; c");
        assert_eq!(png_size(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x04\0\0\0\x02\0\x08"), Some((1024, 512)));
        assert_eq!(png_size(b"GIF89a"), None);
    }
}
