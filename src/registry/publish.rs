//! `saanru publish`: checks a package, shows what it is made of and copies it into a
//! registry. A version that is there already never changes.

use super::files::{self, Files, Take};
use super::git::{self, Cache};
use super::project::{here, location};
use super::source::{inside, Location, Place, Registry};
use super::version::Version;
use crate::link::{Link, Linked};
use crate::loader::SOURCE_EXTENSION;
use crate::manifest::{self, Manifest, Origin, MANIFEST_FILE};
use crate::packages::needs;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// The name and the version, once the manifest has everything that a registry wants.
fn identity(m: &Manifest) -> Result<(String, Version), String> {
    let mut missing = Vec::new();
    for (key, value) in [("name", &m.name), ("version", &m.version), ("description", &m.description), ("license", &m.license)] {
        if value.as_deref().is_none_or(|v| v.trim().is_empty()) {
            missing.push(format!("`{}`", key));
        }
    }
    if !missing.is_empty() {
        return Err(format!("`[package]` in saanru.toml needs {}, which everybody who looks for a package reads", missing.join(", ")));
    }
    let name = m.name.clone().unwrap_or_default();
    super::package_name(&name)?;
    for dep in &m.deps {
        let folder = match &dep.from {
            Origin::Path(path) => path,
            Origin::Git { url, .. } if !git::is_url(url) => url,
            _ => continue,
        };
        return Err(format!("saanru.toml:{}: `{}` is in the folder {}, which nobody else has; publish it first, then ask for its version", dep.line, dep.alias, folder));
    }
    Ok((name, Version::parse(m.version.as_deref().unwrap_or(""))?))
}

/// Checks the package as the library that others see, and that it needs no file which is
/// not part of it.
fn check(dir: &Path, packed: &HashSet<&str>) -> Result<(), String> {
    let lib = dir.join("src/lib").with_extension(SOURCE_EXTENSION);
    if !lib.is_file() {
        return Err(format!("{} is not there, and that is the file others load", lib.display()));
    }
    let file = lib.display().to_string();
    if let Err(diags) = crate::analyze_inner(&file, None, false) {
        for d in &diags {
            crate::emit(false, &d.file, d.line, d.col, d.phase, &d.msg);
        }
        return Err("the package has errors, so it was not published".to_string());
    }
    let packages: Vec<_> = super::installed(dir)?.into_iter().map(|(_, dir)| dir).collect();
    for file in crate::ast::module_files().iter().filter(|f| !f.is_empty()) {
        let path = Path::new(file);
        let is_std = path.starts_with(crate::loader::BUNDLED) || path.parent().is_some_and(|d| d.ends_with("std"));
        let inside = path.strip_prefix(dir).ok().and_then(Path::to_str).map(|p| p.replace('\\', "/"));
        // Whoever uses the package gets the modules for its crates with the crates.
        if is_std && inside.is_none() || crate::loader::is_crate(path) || packages.iter().any(|p| path.starts_with(p)) || inside.is_some_and(|p| packed.contains(p.as_str())) {
            continue;
        }
        return Err(format!("the package uses {}, which is not part of it: it is hidden, ignored by git or outside of `src`", file));
    }
    Ok(())
}

/// Checks that `[link]` names nothing which is not part of the package, and that its sources for this system can be
/// compiled with what is. Without a C compiler nobody can say which headers they have.
fn check_sources(dir: &Path, name: &str, link: &Link, packed: &HashSet<&str>) -> Result<(), String> {
    const WHERE: &str = "is not part of the package: it is hidden, ignored by git, or in another folder than `interop` and `src`";
    if let Some((file, line)) = link.sources().find(|(f, _)| !packed.contains(f.as_str())) {
        return Err(format!("saanru.toml:{line}: `{file}` {WHERE}"));
    }
    let mut own = Linked::new(crate::link::System::HERE);
    own.add(name, dir, link, true);
    // The paths in flags that lead into this folder.
    for flag in &own.flags {
        let Some((_, path)) = flag.split_once(&*dir.display().to_string()) else { continue };
        let path = path.split(',').next().unwrap_or(path).trim_matches('/');
        if !packed.iter().any(|p| p.strip_prefix(path).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))) {
            return Err(format!("`{path}` in the `flags` of `[link]` {WHERE}"));
        }
    }
    let Ok(cc) = crate::cc::compiler() else { return Ok(()) };
    let objects = own.compile(&cc, None, &["-O1".to_string()], &[]).map_err(|e| format!("the sources of the package have errors, so it was not published: {e}"))?;
    let here = fs::canonicalize(dir).map_err(|e| format!("cannot read {}: {}", dir.display(), e))?;
    for (object, source) in objects.iter().zip(&own.sources) {
        let files = object.files().into_iter().filter_map(|f| fs::canonicalize(f).ok());
        let mut inside = files.filter_map(|f| Some(f.strip_prefix(&here).ok()?.to_str()?.to_string()));
        if let Some(file) = inside.find(|f| !packed.contains(f.as_str())) {
            return Err(format!("`{}` includes `{file}`, which {WHERE}", source.name));
        }
    }
    Ok(())
}

fn size(bytes: u64) -> String {
    if bytes < 1024 { format!("{} bytes", bytes) } else { format!("{:.1} KB", bytes as f64 / 1024.0) }
}

/// Publishes the package that the working directory is in.
pub fn run(registry: Option<&str>, dry_run: bool, offline: bool) -> Result<(), String> {
    let dir = here()?;
    let m = manifest::load_own(&dir.join(MANIFEST_FILE)).map_err(|e| e.to_string())?;
    let (name, version) = identity(&m)?;
    let at = location(m.registry.as_deref(), registry, &dir)?;
    if offline && !dry_run && matches!(at.place, Place::Git { .. }) {
        return Err(format!("{} cannot be reached without the network; leave out `--offline` and `SAANRU_OFFLINE`", at.shown));
    }

    let all: Vec<String> = files::list(&dir, Take::Packed)?.into_iter().map(|(p, _)| p).collect();
    let ignored = git::ignored(&dir, &all)?;
    if ignored.contains(MANIFEST_FILE) {
        return Err("git ignores `saanru.toml`, without which there is no package; take it out of `.gitignore`".to_string());
    }
    let files = files::read(&dir, all.into_iter().filter(|p| !ignored.contains(p)))?;
    let text = |path: &str| files.iter().find(|(p, _)| p == path).map(|(_, b)| String::from_utf8_lossy(b).into_owned());
    let notes = needs::publishable(&needs::FILES.map(text), text("interop/rust/src/lib.rs").as_deref())?;
    let packed = files.iter().map(|(p, _)| p.as_str()).collect();
    check(&dir, &packed)?;
    check_sources(&dir, &name, &m.link, &packed)?;

    notes.iter().for_each(|n| eprintln!("note: {}", n));

    let mut cache = Cache::new(offline)?;
    match is_published(&at, &name, &version, &mut cache) {
        Ok(true) => return Err(already(&name, &version, &at)),
        Ok(false) => {}
        Err(e) if dry_run => eprintln!("note: cannot look whether this version is there already: {}", e),
        Err(e) => return Err(e),
    }
    for (path, bytes) in &files {
        println!("{:>10}  {}", size(bytes.len() as u64), path);
    }
    println!("{:>10}  in {} file(s)", size(files.iter().map(|(_, b)| b.len() as u64).sum()), files.len());

    if dry_run {
        println!("nothing was written; `saanru publish` would add {} {} to {}", name, version, at.shown);
        return Ok(());
    }
    match &at.place {
        Place::Folder(folder) => into_folder(folder, &at, &name, &version, &files)?,
        Place::Git { url, folder } => into_repository(url, folder, &at, &name, &version, &files, &mut cache)?,
    }
    println!("published {} {} to {}", name, version, at.shown);
    Ok(())
}

fn already(name: &str, version: &Version, at: &Location) -> String {
    format!("{} {} is in {} already, and a published version never changes; give the package a higher `version`", name, version, at.shown)
}

fn is_published(at: &Location, name: &str, version: &Version, cache: &mut Cache) -> Result<bool, String> {
    if let Place::Git { url, .. } = &at.place {
        if !cache.offline && cache.repo(url)?.remote_refs()?.is_empty() {
            return Ok(false);
        }
    }
    let mut registry = Registry::open(at.clone(), cache, false)?;
    Ok(registry.versions(name, cache)?.iter().any(|(v, _)| v == version))
}

fn into_folder(folder: &Path, at: &Location, name: &str, version: &Version, files: &Files) -> Result<(), String> {
    let package = folder.join(name);
    let new = package.join(format!(".{}-{}", version, std::process::id()));
    let to = package.join(version.to_string());
    let done = files::write(&new, files).and_then(|_| {
        // This fails if somebody else published it in the meantime.
        fs::rename(&new, &to).map_err(|e| if to.exists() { already(name, version, at) } else { format!("cannot write {}: {}", to.display(), e) })
    });
    if done.is_err() {
        let _ = fs::remove_dir_all(&new);
        let _ = fs::remove_dir(&package);
    }
    done
}

fn into_repository(url: &str, folder: &str, at: &Location, name: &str, version: &Version, files: &Files, cache: &mut Cache) -> Result<(), String> {
    let branch = format!("publish-{}-{}", name, version);
    let repo = cache.clone(url, &branch)?;
    let target = inside(&inside(folder, name), &version.to_string());
    let (to, parent) = repo.default_branch()?;
    let done = match &parent {
        Some(commit) if !repo.files(commit, &target)?.is_empty() => Err(already(name, version, at)),
        _ => repo.commit_files(parent.as_deref(), &target, files, &format!("Publish {} {}", name, version), &branch),
    };
    if let Err(e) = done {
        let _ = fs::remove_dir_all(repo.dir());
        return Err(e);
    }
    if let Err(said) = repo.push(&branch, &to) {
        return Err(format!("{} did not take the package: {}\n{}", url, said, pull_request(url, &repo.dir().display().to_string(), &branch, &to)));
    }
    let _ = fs::remove_dir_all(repo.dir());
    Ok(())
}

/// How the commit can still get into the registry.
fn pull_request(url: &str, dir: &str, branch: &str, to: &str) -> String {
    let start = format!("The commit is the branch `{}` in {}.\nIf somebody else published just now, run `saanru publish` again. If you may not push there, offer it as a pull request:", branch, dir);
    let github = url.strip_prefix("https://github.com/").or_else(|| url.strip_prefix("git@github.com:")).map(|p| p.trim_end_matches('/').trim_end_matches(".git"));
    let commands = match github {
        Some(path) => {
            let repository = path.rsplit('/').next().unwrap_or(path);
            vec![
                format!("gh repo fork {} --clone=false", path),
                format!("git -C '{}' push https://github.com/YOUR-NAME/{}.git {}", dir, repository, branch),
                format!("gh pr create --repo {} --base {} --head YOUR-NAME:{} --fill", path, to, branch),
            ]
        }
        None => vec![format!("git -C '{}' push ADDRESS-OF-YOUR-COPY {}", dir, branch), format!("# then ask the owner of {} to merge that branch into {}", url, to)],
    };
    format!("{}\n  {}", start, commands.join("\n  "))
}
