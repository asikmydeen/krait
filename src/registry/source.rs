//! A registry: a folder with `NAME/VERSION/saanru.toml` and the other files of each version,
//! on this machine or in a git repository. There is no server and no index.

use super::files::{self, Files};
use super::git::{self, Blob, Cache};
use super::version::Version;
use crate::manifest::{self, GitRef, Manifest, Origin, MANIFEST_FILE};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Where packages come from unless `SAANRU_REGISTRY` or the manifest says otherwise.
pub const DEFAULT: &str = "https://github.com/asikmydeen/saanru#registry-saanru";

/// An empty file with this name next to its `saanru.toml` takes a version back. It is no
/// part of the package, whose hash it would change.
const YANKED: &str = "yanked";

/// Where a registry is.
#[derive(Clone)]
pub struct Location {
    /// As a lock and a message have it.
    pub shown: String,
    pub place: Place,
}

#[derive(Clone)]
pub enum Place {
    Folder(PathBuf),
    Git { url: String, folder: String },
}

impl Location {
    /// A path, or the address of a git repository with `#folder` if it is not at its top.
    /// Relative paths start in `base`, and are shown as they are if everybody who reads
    /// them knows that.
    pub fn parse(text: &str, base: &Path, known_base: bool) -> Result<Location, String> {
        let repository = |head: &str| {
            let at = base.join(head);
            if git::is_url(head) { Some(head.to_string()) } else { git::is_bare(&at).then(|| at.display().to_string()) }
        };
        let split = text.rsplit_once('#').and_then(|(head, folder)| Some((repository(head)?, folder)));
        let place = match split.or_else(|| Some((repository(text)?, ""))) {
            Some((url, folder)) => {
                let folder = folder.trim_matches('/').to_string();
                if !folder.is_empty() {
                    files::admit(&folder)?;
                }
                Place::Git { url, folder }
            }
            None if text.is_empty() => return Err("the location of the registry is empty; write a folder or the address of a git repository".to_string()),
            None => Place::Folder(base.join(text)),
        };
        let shown = if known_base || git::is_url(text) { text.to_string() } else { base.join(text).display().to_string() };
        Ok(Location { shown, place })
    }
}

/// A version in a registry.
struct Release {
    version: Version,
    yanked: bool,
    /// In git; of a folder the files are looked up when somebody wants them.
    blobs: Vec<Blob>,
}

pub struct Registry {
    pub at: Location,
    /// The commit that is read, of a git repository.
    commit: String,
    packages: HashMap<String, Vec<Release>>,
}

impl Registry {
    /// With `cached`, what the cache has of it is good enough.
    pub fn open(at: Location, cache: &mut Cache, cached: bool) -> Result<Registry, String> {
        let commit = match &at.place {
            Place::Folder(dir) if !dir.is_dir() => {
                return Err(format!("there is no folder {}, where the registry should be; create it, or name another one with `SAANRU_REGISTRY` or `[registry] url`", at.shown));
            }
            Place::Folder(_) => String::new(),
            Place::Git { url, .. } => cache.repo(url)?.commit(&GitRef::Newest, cached)?,
        };
        Ok(Registry { at, commit, packages: HashMap::new() })
    }

    /// The names of all packages, sorted.
    pub fn names(&self, cache: &mut Cache) -> Result<Vec<String>, String> {
        let mut names = match &self.at.place {
            Place::Folder(dir) => {
                let denied = |e: std::io::Error| format!("cannot read {}: {}", dir.display(), e);
                let all = fs::read_dir(dir).map_err(denied)?.collect::<Result<Vec<_>, _>>().map_err(denied)?;
                all.into_iter().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().into_string().ok()).collect()
            }
            Place::Git { url, folder } => {
                let repo = cache.repo(url)?;
                let names = repo.folders(&self.commit, folder)?;
                if names.is_empty() && repo.files(&self.commit, folder)?.is_empty() {
                    let place = if folder.is_empty() { "nothing".to_string() } else { format!("no folder `{}`", folder) };
                    return Err(format!("there is {} in {}, so no package was published there yet; `SAANRU_REGISTRY` or `[registry] url` name another registry", place, url));
                }
                names
            }
        };
        names.retain(|n| super::package_name(n).is_ok());
        names.sort();
        Ok(names)
    }

    /// Reads which versions of the packages there are, and which of them are taken back.
    fn releases(&mut self, name: &str, cache: &mut Cache) -> Result<&[Release], String> {
        if !self.packages.contains_key(name) {
            let found = match &self.at.place {
                Place::Folder(dir) => folder_releases(&dir.join(name))?,
                Place::Git { url, folder } => {
                    let blobs = cache.repo(url)?.files(&self.commit, &inside(folder, name))?;
                    // The manifests, which decide between the versions, in one go.
                    let manifests = blobs.iter().filter(|b| b.is_file && b.path.split('/').nth(1) == Some(MANIFEST_FILE));
                    cache.repo(url)?.prefetch(manifests.map(|b| b.id.as_str()))?;
                    group(blobs)
                }
            };
            self.packages.insert(name.to_string(), found);
        }
        Ok(&self.packages[name])
    }

    /// Reads all packages at once, before somebody looks at many of them.
    pub fn load_all(&mut self, cache: &mut Cache) -> Result<(), String> {
        let Place::Git { url, folder } = &self.at.place else { return Ok(()) };
        let mut by_name: HashMap<String, Vec<Blob>> = HashMap::new();
        for mut blob in cache.repo(url)?.files(&self.commit, folder)? {
            if let Some((name, path)) = blob.path.split_once('/') {
                let name = name.to_string();
                blob.path = path.to_string();
                by_name.entry(name).or_default().push(blob);
            }
        }
        self.packages = by_name.into_iter().map(|(name, blobs)| (name, group(blobs))).collect();
        let newest = self.packages.values().filter_map(|all| all.iter().find(|r| !r.yanked));
        let manifests = newest.filter_map(|r| r.blobs.iter().find(|b| b.is_file && b.path == MANIFEST_FILE));
        cache.repo(url)?.prefetch(manifests.map(|b| b.id.as_str()))
    }

    /// The versions of a package, the newest first, and whether each was taken back.
    pub fn versions(&mut self, name: &str, cache: &mut Cache) -> Result<Vec<(Version, bool)>, String> {
        Ok(self.releases(name, cache)?.iter().map(|r| (r.version.clone(), r.yanked)).collect())
    }

    /// Says that there is no such package, and which one may be meant.
    pub fn no_package(&self, name: &str, cache: &mut Cache) -> String {
        let names = match self.names(cache) {
            Ok(names) => names,
            Err(why) => return format!("there is no package `{}`: {}", name, why),
        };
        let near = crate::suggest::closest(name, names.iter().map(String::as_str));
        let hint = near.first().map_or_else(|| "; `saanru search` lists what there is".to_string(), |n| format!("; did you mean `{}`?", n));
        format!("there is no package `{}` in {}{}", name, self.at.shown, hint)
    }

    fn blobs(&mut self, name: &str, version: &Version, cache: &mut Cache) -> Result<Vec<Blob>, String> {
        let release = self.releases(name, cache)?.iter().find(|r| r.version == *version);
        release.map(|r| r.blobs.clone()).ok_or_else(|| format!("`{}` {} is not in {}", name, version, self.at.shown))
    }

    /// All files of a version, or only its manifest.
    fn read(&mut self, name: &str, version: &Version, manifest: bool, cache: &mut Cache) -> Result<Files, String> {
        let mut blobs = self.blobs(name, version, cache)?;
        let wrong = |why: String| format!("`{}` {} in {} is refused: {}", name, version, self.at.shown, why);
        match &self.at.place {
            Place::Folder(dir) => {
                let dir = dir.join(name).join(version.to_string());
                let list = if manifest {
                    let is_file = fs::symlink_metadata(dir.join(MANIFEST_FILE)).is_ok_and(|m| m.is_file());
                    if !is_file {
                        return Err(wrong("it has no `saanru.toml`".to_string()));
                    }
                    vec![MANIFEST_FILE.to_string()]
                } else {
                    let list = files::list(&dir, files::Take::All).map_err(wrong)?;
                    list.into_iter().map(|(p, _)| p).filter(|p| p != YANKED).collect()
                };
                files::read(&dir, list)
            }
            Place::Git { url, .. } => {
                let wanted = check(&mut blobs, |_| true);
                wanted.map_err(wrong)?;
                blobs.retain(|b| if manifest { b.path == MANIFEST_FILE } else { b.path != YANKED });
                cache.repo(url)?.read(&blobs).map_err(wrong)
            }
        }
    }

    /// Gets the files of several versions in one go. One that is not there is for `files`
    /// to report.
    pub fn prefetch<'n>(&mut self, wanted: impl Iterator<Item = (&'n str, &'n Version)>, cache: &mut Cache) -> Result<(), String> {
        let Place::Git { url, .. } = self.at.place.clone() else { return Ok(()) };
        let blobs: Vec<Blob> = wanted.flat_map(|(name, version)| self.blobs(name, version, cache).unwrap_or_default()).collect();
        cache.repo(&url)?.prefetch(blobs.iter().filter(|b| b.is_file).map(|b| b.id.as_str()))
    }

    pub fn files(&mut self, name: &str, version: &Version, cache: &mut Cache) -> Result<Files, String> {
        self.read(name, version, false, cache)
    }

    /// The manifest of a version, if it is of the package and version that it is for.
    pub fn manifest(&mut self, name: &str, version: &Version, cache: &mut Cache) -> Result<Manifest, String> {
        let files = self.read(name, version, true, cache)?;
        manifest_in(&files, name, version).map_err(|why| format!("`{}` {} in {} is refused: {}", name, version, self.at.shown, why))
    }
}

/// `name` below `folder`, which may be the top.
pub fn inside(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_string() } else { format!("{}/{}", folder, name) }
}

/// The versions in the folder of a package, the newest first.
fn folder_releases(dir: &Path) -> Result<Vec<Release>, String> {
    let linked = |path: &Path| fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
    let refused = |path: &Path| Err(format!("{} is a symbolic link, which a registry cannot have", path.display()));
    if linked(dir) {
        return refused(dir);
    }
    let Ok(entries) = fs::read_dir(dir) else { return Ok(Vec::new()) };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| format!("cannot read {}: {}", dir.display(), e))?.path();
        let Some(version) = path.file_name().and_then(|n| n.to_str()).and_then(|n| Version::parse(n).ok()) else { continue };
        if linked(&path) {
            return refused(&path);
        }
        found.push(Release { yanked: path.join(YANKED).exists(), version, blobs: Vec::new() });
    }
    found.sort_by(|a, b| b.version.cmp(&a.version));
    Ok(found)
}

/// Sorts the files of a package by the version they are of, the newest first.
fn group(blobs: Vec<Blob>) -> Vec<Release> {
    let mut found: HashMap<String, Release> = HashMap::new();
    for mut blob in blobs {
        let Some((folder, path)) = blob.path.split_once('/') else { continue };
        let Ok(version) = Version::parse(folder) else { continue };
        let release = found.entry(folder.to_string()).or_insert_with(|| Release { version, yanked: false, blobs: Vec::new() });
        release.yanked |= path == YANKED;
        blob.path = path.to_string();
        release.blobs.push(blob);
    }
    let mut found: Vec<Release> = found.into_values().collect();
    found.sort_by(|a, b| b.version.cmp(&a.version));
    found
}

/// Leaves those of the files that a package can have and that are `wanted`, sorted.
fn check(blobs: &mut Vec<Blob>, wanted: fn(&str) -> bool) -> Result<(), String> {
    let mut error = None;
    blobs.retain(|b| match files::admit(&b.path) {
        Ok(admitted) => admitted && wanted(&b.path),
        Err(e) => {
            error.get_or_insert(e);
            false
        }
    });
    if let Some(link) = blobs.iter().find(|b| !b.is_file) {
        return Err(format!("`{}` is a symbolic link or a repository of its own, which a package cannot have", link.path));
    }
    blobs.sort_by(|a, b| a.path.cmp(&b.path));
    error.map_or_else(|| files::no_twins(blobs.iter().map(|b| b.path.as_str())), Err)
}

/// The files of the package at the top of a repository: what `saanru publish` would pack.
pub fn repository_files(url: &str, commit: &str, cache: &mut Cache) -> Result<Files, String> {
    let repo = cache.repo(url)?;
    let mut blobs = repo.files(commit, "")?;
    check(&mut blobs, files::is_packed).map_err(|why| format!("the package in {} is refused: {}", url, why))?;
    repo.read(&blobs)
}

fn text(files: &Files) -> Result<&str, String> {
    let file = files.iter().find(|(p, _)| p == MANIFEST_FILE).ok_or("it has no `saanru.toml`")?;
    std::str::from_utf8(&file.1).map_err(|_| "its `saanru.toml` is not UTF-8".to_string())
}

/// The manifest among the files of a package that somebody else made.
pub fn foreign_manifest(files: &Files) -> Result<Manifest, String> {
    let m = manifest::parse(text(files)?, Path::new(MANIFEST_FILE)).map_err(|e| e.to_string())?;
    let leads_out = m.deps.iter().find(|d| match &d.from {
        Origin::Path(_) => true,
        Origin::Git { url, .. } => !git::is_url(url),
        Origin::Registry(_) => false,
    });
    match leads_out {
        Some(d) => Err(format!("saanru.toml:{}: `{}` comes from a folder outside of the package", d.line, d.alias)),
        None => Ok(m),
    }
}

pub fn manifest_in(files: &Files, name: &str, version: &Version) -> Result<Manifest, String> {
    let m = foreign_manifest(files)?;
    let (n, v) = (m.name.as_deref().unwrap_or(""), m.version.as_deref().unwrap_or(""));
    if n != name || v != version.to_string() {
        return Err(format!("its `saanru.toml` is of `{}` {}", n.escape_debug(), v.escape_debug()));
    }
    Ok(m)
}
