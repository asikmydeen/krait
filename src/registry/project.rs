//! `saanru install`, `remove`, `update` and `search`. The first three choose the packages
//! of a project, put them into `.saanru/packages` and write `packages.lock`. What the packages
//! need of other languages comes first (`packages/needs.rs`), and goes back if something fails
//! later. The manifest and the lock are the last to be written, so then they are as they were.

use super::files::{self, Files};
use super::git::{self, Cache};
use super::graph::{seal, INSTALLED};
use super::lock::{self, Locked, Source};
use super::resolve::{self, Choice, Need, Offer, Wants};
use super::source::{self, Location, Registry};
use super::version::{Requirement, Version};
use super::{edit, package_name};
use crate::manifest::{self, Dependency, GitRef, Manifest, Origin, MANIFEST_FILE};
use crate::packages::needs;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};

/// The project that the working directory is in. No other `saanru` changes it meanwhile.
struct Project {
    dir: PathBuf,
    text: String,
    lock: Option<Vec<Locked>>,
    _alone: File,
}

/// The folder of that project.
pub fn here() -> Result<PathBuf, String> {
    let found = manifest::find(Path::new(".")).ok_or("there is no `saanru.toml` in this folder or above it; `saanru new DIR` makes a package")?;
    Ok(super::graph::project(found.parent().unwrap_or(Path::new("."))).to_path_buf())
}

/// Another program sees the old file or the new one, and never half of it. A link to the
/// file stays one.
fn write(path: &Path, text: &str) -> Result<(), String> {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let new = path.with_file_name(name);
    fs::write(&new, text).and_then(|_| fs::rename(&new, &path)).map_err(|e| {
        let _ = fs::remove_file(&new);
        format!("cannot write {}: {}", path.display(), e)
    })
}

/// A package that was chosen, and its files if they have to be installed.
type Chosen = (Locked, Option<Files>);

impl Project {
    fn open() -> Result<Project, String> {
        let dir = here()?;
        let packages = dir.join(INSTALLED);
        let denied = |e: std::io::Error| format!("cannot write {}: {}", packages.display(), e);
        fs::create_dir_all(&packages).map_err(denied)?;
        let alone = git::lock(&packages.join("lock")).map_err(denied)?;
        // What is in here follows from the lock, so the project's repository needs none of it.
        fs::write(packages.join(".gitignore"), "*\n").map_err(denied)?;
        let path = dir.join(MANIFEST_FILE);
        let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
        let lock = lock::read(&dir)?;
        Ok(Project { dir, text, lock, _alone: alone })
    }

    fn parse(&self, text: &str) -> Result<Manifest, String> {
        manifest::parse_own(text, &self.dir.join(MANIFEST_FILE)).map_err(|e| e.to_string())
    }

    fn sources(&self, m: &Manifest, update: &dyn Fn(&str) -> bool, offline: bool) -> Result<Sources, String> {
        let locked = self.lock.clone().unwrap_or_default();
        Ok(Sources {
            project: self.dir.clone(),
            cache: Cache::new(offline)?,
            keep: locked.iter().filter(|l| !update(&l.name)).cloned().collect(),
            locked,
            location: location(m.registry.as_deref(), None, &self.dir)?,
            registry: None,
            these: Vec::new(),
            by_key: HashMap::new(),
            read: HashMap::new(),
        })
    }

    /// Chooses the packages for the manifest `text` and installs them. In `text` the
    /// dependencies `any` ask for any version, and get the one that was chosen. With `all` it
    /// also installs what the project lists of other languages.
    fn change(&self, text: &str, any: &[String], sources: &mut Sources, all: bool) -> Result<(), String> {
        let chosen = sources.choose(&self.parse(text)?)?;
        let mut text = text.to_string();
        for name in any {
            if let Some((l, _)) = chosen.iter().find(|(l, _)| l.name == *name) {
                let from = Origin::Registry(Requirement::parse(&l.version)?);
                text = edit::set(&text, name, &edit::value(&Dependency { alias: name.clone(), package: None, from, line: 0 }))?;
            }
        }
        self.parse(&text)?;
        // Another run that was killed may have left some.
        let staging = self.dir.join(INSTALLED).join("new");
        let _ = fs::remove_dir_all(&staging);
        let needs = needs::settle(&self.dir, &self.needs(&chosen), all, sources.cache.offline)?;
        let result = self.apply(&text, &chosen, &staging);
        let _ = fs::remove_dir_all(&staging);
        result.map_err(|e| needs.undo(e))?;
        self.report(&chosen);
        needs.report();
        needs.restore()
    }

    /// What each package says that it needs of other languages.
    fn needs(&self, chosen: &[Chosen]) -> Vec<needs::Package> {
        let folder = |l: &Locked| if let Source::Path(p) = &l.source { Some(self.dir.join(p)) } else { None };
        chosen.iter().map(|(l, files)| needs::Package { name: l.name.clone(), folder: folder(l), texts: needs::FILES.map(|path| self.text_of(l, files, path)) }).collect()
    }

    /// A file of a package, wherever that is now.
    fn text_of(&self, l: &Locked, files: &Option<Files>, path: &str) -> Option<String> {
        match (files, &l.source) {
            (Some(files), _) => files.iter().find(|(p, _)| p == path).and_then(|(_, b)| String::from_utf8(b.clone()).ok()),
            (None, Source::Path(folder)) => fs::read_to_string(self.dir.join(folder).join(path)).ok(),
            (None, _) => fs::read_to_string(self.dir.join(INSTALLED).join(l.folder()).join(path)).ok(),
        }
    }

    fn apply(&self, text: &str, chosen: &[Chosen], staging: &Path) -> Result<(), String> {
        let packages = self.dir.join(INSTALLED);
        let new = || chosen.iter().filter_map(|(l, files)| Some((l, files.as_ref()?)));
        for (l, files) in new() {
            files::write(&staging.join(l.folder()), files)?;
        }
        for (l, _) in new() {
            let to = packages.join(l.folder());
            let denied = |e: std::io::Error| format!("cannot write {}: {}", to.display(), e);
            // The seal goes first and comes last: without it nobody takes the folder for
            // an installed package.
            let seal = seal(&to);
            let _ = fs::remove_file(&seal);
            if to.exists() {
                fs::remove_dir_all(&to).map_err(denied)?;
            }
            fs::rename(staging.join(l.folder()), &to).map_err(denied)?;
            fs::write(&seal, l.sha256.as_deref().unwrap_or("")).map_err(denied)?;
        }

        let manifest = self.dir.join(MANIFEST_FILE);
        if text != self.text {
            write(&manifest, text)?;
        }
        let locked: Vec<Locked> = chosen.iter().map(|(l, _)| l.clone()).collect();
        let without = self.lock.is_none() && locked.is_empty();
        if !without && self.lock.as_ref() != Some(&locked) {
            if let Err(e) = write(&self.dir.join(lock::FILE), &lock::write(&locked)) {
                if text != self.text {
                    write(&manifest, &self.text)?;
                }
                return Err(e);
            }
        }

        // What nobody uses any more only costs space, so it does not matter if this fails.
        let used: HashSet<String> = locked.iter().map(Locked::folder).collect();
        for entry in fs::read_dir(&packages).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let folder = name.strip_suffix(".sha256").unwrap_or(&name);
            if folder.contains('-') && !used.contains(folder) {
                let _ = if name == folder { fs::remove_dir_all(entry.path()) } else { fs::remove_file(entry.path()) };
            }
        }
        Ok(())
    }

    /// A line for each package that is not as it was, and what it is linked with.
    fn report(&self, chosen: &[Chosen]) {
        let old = self.lock.as_deref().unwrap_or_default();
        let mut lines = Vec::new();
        for (l, files) in chosen {
            let shown = lines.len();
            let before = old.iter().find(|o| o.name == l.name);
            match (before, &l.source) {
                (Some(o), _) if o.version != l.version => lines.push(format!("updated {} {} to {}", l.name, o.version, l.version)),
                (Some(o), Source::Git { commit, .. }) if o.source != l.source => lines.push(format!("updated {} {} to commit {}", l.name, l.version, commit)),
                (None, Source::Path(path)) => lines.push(format!("added {} {} from {}", l.name, l.version, path)),
                _ if files.is_some() || before.is_none() => lines.push(format!("installed {} {}", l.name, l.version)),
                _ => {}
            }
            if lines.len() > shown {
                let m = self.text_of(l, files, MANIFEST_FILE).and_then(|t| manifest::parse(&t, Path::new(MANIFEST_FILE)).ok());
                lines.extend(m.iter().flat_map(|m| m.link.told()).map(|what| format!("  {what}")));
            }
        }
        let gone = old.iter().filter(|o| !chosen.iter().any(|(l, _)| l.name == o.name));
        lines.extend(gone.map(|o| format!("removed {} {}", o.name, o.version)));
        // A project that only has packages of other languages hears about those.
        if lines.is_empty() && !(chosen.is_empty() && crate::packages::has_any(&self.dir)) {
            lines.push(format!("nothing to do, {} package(s) in use", chosen.len()));
        }
        lines.iter().for_each(|l| println!("{}", l));
    }
}

/// The registry of a project: the first of `--registry`, `SAANRU_REGISTRY`, its manifest and
/// the one of Saanru.
pub fn location(manifest: Option<&str>, flag: Option<&str>, project: &Path) -> Result<Location, String> {
    if let Some(text) = flag.map(str::to_string).or_else(from_environment) {
        let cwd = std::env::current_dir().map_err(|e| format!("cannot read the working directory: {}", e))?;
        return Location::parse(&text, &cwd, false);
    }
    Location::parse(manifest.unwrap_or(source::DEFAULT), project, true)
}

fn from_environment() -> Option<String> {
    std::env::var("SAANRU_REGISTRY").ok().filter(|v| !v.is_empty())
}

/// A package from a folder or a git repository.
struct This {
    name: String,
    version: String,
    source: Source,
    /// Where its relative paths start.
    dir: PathBuf,
    deps: Vec<Dependency>,
    /// What to install: nothing for a folder, and for what is installed already.
    files: Option<Files>,
    sha256: Option<String>,
}

/// Everything that packages can come from, for one run.
struct Sources {
    project: PathBuf,
    cache: Cache,
    /// The packages in the lock, and those of them that are not to be updated.
    locked: Vec<Locked>,
    keep: Vec<Locked>,
    location: Location,
    registry: Option<Registry>,
    these: Vec<This>,
    by_key: HashMap<String, usize>,
    /// The files of locked packages, and whether they are installed.
    read: HashMap<String, (Files, bool)>,
}

impl Sources {
    fn choose(&mut self, m: &Manifest) -> Result<Vec<Chosen>, String> {
        self.read_kept();
        let dir = self.project.clone();
        let mut needs = Vec::new();
        for dep in &m.deps {
            needs.extend(self.need(dep, &dir).map_err(|e| if dep.line > 0 { format!("saanru.toml:{}: {}", dep.line, e) } else { e })?);
        }
        let chosen = resolve::resolve(self, needs)?;
        if self.registry.is_some() {
            let kept = self.keep.clone();
            let (registry, cache) = self.registry()?;
            let new = chosen.iter().filter_map(|(name, choice)| match choice {
                Choice::Version(v) if !kept.iter().any(|l| l.name == *name && l.number().as_ref() == Some(v)) => Some((name.as_str(), v)),
                _ => None,
            });
            registry.prefetch(new, cache)?;
        }
        chosen.into_iter().map(|(name, choice)| self.chosen(name, choice)).collect()
    }

    /// Reads the packages of the lock that are installed, and gets the others in one go
    /// from each registry. What goes wrong here goes wrong again when a package is needed,
    /// and only then does it matter.
    fn read_kept(&mut self) {
        let mut missing: HashMap<String, Vec<Locked>> = HashMap::new();
        for l in self.keep.clone() {
            let Source::Registry(shown) = &l.source else { continue };
            match self.installed(&l) {
                Some(files) => drop(self.read.insert(l.folder(), (files, true))),
                None => missing.entry(shown.clone()).or_default().push(l),
            }
        }
        for (shown, all) in missing {
            let versions: Vec<(String, Version)> = all.into_iter().filter_map(|l| Some((l.name.clone(), l.number()?))).collect();
            let registry = self.location_of(&shown).and_then(|at| Registry::open(at, &mut self.cache, true));
            let _ = registry.and_then(|mut r| r.prefetch(versions.iter().map(|(n, v)| (n.as_str(), v)), &mut self.cache));
        }
    }

    /// Where to get what the lock has from the registry `shown`. The hash says whether it is
    /// the same, wherever it comes from.
    fn location_of(&self, shown: &str) -> Result<Location, String> {
        if from_environment().is_some() { Ok(self.location.clone()) } else { Location::parse(shown, &self.project, true) }
    }

    fn chosen(&mut self, name: String, choice: Choice) -> Result<Chosen, String> {
        let version = match choice {
            Choice::Version(version) => version,
            Choice::This(this) => {
                let this = &mut self.these[this];
                let files = this.files.take();
                let l = Locked { name, version: this.version.clone(), source: this.source.clone(), sha256: this.sha256.clone() };
                return Ok(self.missing(l, files));
            }
        };
        if let Some(l) = self.kept(&name).filter(|l| l.number().as_ref() == Some(&version)) {
            self.locked_files(&l)?;
            let (files, installed) = self.read.remove(&l.folder()).expect("read above");
            return Ok((l, (!installed).then_some(files)));
        }
        let (registry, cache) = self.registry()?;
        let files = registry.files(&name, &version, cache)?;
        let source = Source::Registry(registry.at.shown.clone());
        let l = Locked { name, version: version.to_string(), source, sha256: Some(files::hash(&files)) };
        Ok(self.missing(l, Some(files)))
    }

    /// Drops the files if they are installed already, as after an update without news.
    fn missing(&self, l: Locked, files: Option<Files>) -> Chosen {
        let files = files.filter(|_| self.installed(&l).is_none());
        (l, files)
    }

    /// The registry of the project, as it is now.
    fn registry(&mut self) -> Result<(&mut Registry, &mut Cache), String> {
        if self.registry.is_none() {
            self.registry = Some(Registry::open(self.location.clone(), &mut self.cache, false)?);
        }
        Ok((self.registry.as_mut().expect("made above"), &mut self.cache))
    }

    /// The entry of the lock for a package from a registry, unless it is to be updated.
    fn kept(&self, name: &str) -> Option<Locked> {
        self.keep.iter().find(|l| l.name == name && matches!(l.source, Source::Registry(_))).cloned()
    }

    /// The files in `.saanru/packages`, if they are what the lock says.
    fn installed(&self, l: &Locked) -> Option<Files> {
        let dir = self.project.join(INSTALLED).join(l.folder());
        let sealed = fs::read_to_string(seal(&dir)).ok() == l.sha256;
        let files = if sealed { files::read_all(&dir).ok()? } else { return None };
        (Some(files::hash(&files)) == l.sha256).then_some(files)
    }

    /// The files of a locked package: from the project, the cache or the registry.
    fn locked_files(&mut self, l: &Locked) -> Result<&Files, String> {
        let key = l.folder();
        if !self.read.contains_key(&key) {
            let found = match self.installed(l) {
                Some(files) => (files, true),
                None => (self.download(l)?, false),
            };
            self.read.insert(key.clone(), found);
        }
        Ok(&self.read[&key].0)
    }

    fn download(&mut self, l: &Locked) -> Result<Files, String> {
        let (Source::Registry(shown), Some(version)) = (&l.source, l.number()) else { return Err(format!("`{}` is from no registry", l.name)) };
        let at = self.location_of(shown)?;
        let mut find = |cached: bool| Registry::open(at.clone(), &mut self.cache, cached)?.files(&l.name, &version, &mut self.cache);
        let files = find(true).or_else(|_| find(false)).map_err(|e| {
            let moved = at.shown != self.location.shown;
            let hint = if moved { format!("; `saanru update {}` looks for it in {}", l.name, self.location.shown) } else { String::new() };
            format!("{}{}", e, hint)
        })?;
        self.same(l, &files, &at.shown)?;
        Ok(files)
    }

    /// Refuses files that are not those the lock was written for.
    fn same(&self, l: &Locked, files: &Files, from: &str) -> Result<(), String> {
        let (hash, wanted) = (files::hash(files), l.sha256.as_deref().unwrap_or(""));
        if hash == wanted {
            return Ok(());
        }
        Err(format!(
            "`{}` {} in {} is not what {} has: its files have the SHA-256 {} and not {}, so somebody changed them; `saanru update {}` takes them as they are now",
            l.name, l.version, from, lock::FILE, hash, wanted, l.name
        ))
    }

    /// What `dep` of the package in `dir` asks for. Nothing if that is the project itself.
    fn need(&mut self, dep: &Dependency, dir: &Path) -> Result<Option<Need>, String> {
        let this = match &dep.from {
            Origin::Registry(r) => return Ok(Some(Need { name: dep.package().to_string(), wants: Wants::Version(r.clone()) })),
            Origin::Path(path) => match self.folder(&dir.join(path), &dep.alias)? {
                Some(this) => this,
                None => return Ok(None),
            },
            Origin::Git { url, at } => self.repository(url, at, dir)?,
        };
        let name = self.these[this].name.clone();
        match &dep.package {
            Some(package) if *package != name => Err(format!("the package in {} is `{}`, and not `{}`", self.origin(this), name, package)),
            _ => Ok(Some(Need { name, wants: Wants::This(this) })),
        }
    }

    fn folder(&mut self, dir: &Path, alias: &str) -> Result<Option<usize>, String> {
        let full = fs::canonicalize(dir).ok().filter(|d| d.is_dir()).ok_or_else(|| format!("`{}` should be in {}, where there is no folder", alias, dir.display()))?;
        let project = fs::canonicalize(&self.project).unwrap_or_else(|_| self.project.clone());
        if full == project {
            return Ok(None);
        }
        let key = full.display().to_string();
        if let Some(this) = self.by_key.get(&key) {
            return Ok(Some(*this));
        }
        let path = dir.join(MANIFEST_FILE);
        let m = if path.is_file() { manifest::load(&path) } else { manifest::parse("", &path) };
        let m = m.map_err(|e| format!("{}: {}", dir.display(), e))?;
        let this = This {
            name: m.name.unwrap_or_else(|| alias.to_string()),
            version: m.version.unwrap_or_else(|| "0.0.0".to_string()),
            source: Source::Path(crate::lock::relative(&project, &full)?),
            dir: dir.to_path_buf(),
            deps: m.deps,
            files: None,
            sha256: None,
        };
        Ok(Some(self.add(key, this)))
    }

    fn add(&mut self, key: String, this: This) -> usize {
        self.these.push(this);
        self.by_key.insert(key, self.these.len() - 1);
        self.these.len() - 1
    }

    fn repository(&mut self, url: &str, at: &GitRef, dir: &Path) -> Result<usize, String> {
        let key = format!("{} {}", url, at);
        if let Some(this) = self.by_key.get(&key) {
            return Ok(*this);
        }
        let full = if git::is_url(url) { url.to_string() } else { dir.join(url).display().to_string() };
        if !git::is_url(url) && !git::is_bare(Path::new(&full)) {
            return Err(format!("{} is no git repository without a working tree; for a folder write `path`, for a repository with one `file:///...`", full));
        }
        let kept = self.keep.iter().find_map(|l| match &l.source {
            Source::Git { url: u, at: a, commit } if u == url && a == at => Some((l.clone(), commit.clone())),
            _ => None,
        });
        let installed = kept.as_ref().and_then(|(l, _)| self.installed(l));
        let is_installed = installed.is_some();
        let (commit, files) = match (kept, installed) {
            (Some((_, commit)), Some(files)) => (commit, files),
            (Some((l, commit)), None) => {
                self.cache.repo(&full)?.need(&commit)?;
                let files = source::repository_files(&full, &commit, &mut self.cache)?;
                self.same(&l, &files, url)?;
                (commit, files)
            }
            (None, _) => {
                let commit = self.cache.repo(&full)?.commit(at, false)?;
                let files = source::repository_files(&full, &commit, &mut self.cache)?;
                (commit, files)
            }
        };
        let refused = |why: String| format!("the package in {} is refused: {}", url, why);
        let m = source::foreign_manifest(&files).map_err(refused)?;
        let name = m.name.unwrap_or_default();
        package_name(&name).map_err(refused)?;
        let version = Version::parse(m.version.as_deref().unwrap_or("")).map_err(refused)?.to_string();
        let sha256 = Some(files::hash(&files));
        let source = Source::Git { url: url.to_string(), at: at.clone(), commit };
        let this = This { name, version, source, dir: PathBuf::new(), deps: m.deps, files: (!is_installed).then_some(files), sha256 };
        Ok(self.add(key, this))
    }
}

impl Offer for Sources {
    fn locked(&mut self, name: &str) -> Result<Option<Version>, String> {
        Ok(self.kept(name).and_then(|l| l.number()))
    }

    fn versions(&mut self, name: &str) -> Result<Vec<Version>, String> {
        let (registry, cache) = self.registry()?;
        let all = registry.versions(name, cache)?;
        if all.is_empty() {
            return Err(registry.no_package(name, cache));
        }
        let (yanked, good): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, yanked)| *yanked);
        let had = |v: &Version| self.locked.iter().any(|l| l.name == name && l.number().as_ref() == Some(v));
        Ok(good.into_iter().chain(yanked.into_iter().filter(|(v, _)| had(v))).map(|(v, _)| v).collect())
    }

    fn needs(&mut self, name: &str, choice: &Choice) -> Result<Vec<Need>, String> {
        let (deps, dir) = match choice {
            Choice::This(this) => (self.these[*this].deps.clone(), self.these[*this].dir.clone()),
            Choice::Version(version) => {
                let m = if let Some(l) = self.kept(name).filter(|l| l.number().as_ref() == Some(version)) {
                    source::manifest_in(self.locked_files(&l)?, name, version).map_err(|why| format!("`{}` {} is refused: {}", name, version, why))?
                } else {
                    let (registry, cache) = self.registry()?;
                    registry.manifest(name, version, cache)?
                };
                (m.deps, PathBuf::new())
            }
        };
        let mut needs = Vec::new();
        for dep in &deps {
            needs.extend(self.need(dep, &dir).map_err(|e| format!("{} (`{}` asks for it)", e, name))?);
        }
        Ok(needs)
    }

    fn version(&self, this: usize) -> Option<Version> {
        Version::parse(&self.these[this].version).ok()
    }

    fn origin(&self, this: usize) -> String {
        match &self.these[this].source {
            Source::Path(path) => path.clone(),
            Source::Git { url, at, .. } => format!("{} ({})", url, at),
            Source::Registry(at) => at.clone(),
        }
    }

    fn on_offer(&mut self, name: &str) -> String {
        const SHOWN: usize = 8;
        if let Some(this) = self.these.iter().find(|t| t.name == name) {
            return format!("`{}` in saanru.toml is {}", name, this.version);
        }
        let Ok((registry, cache)) = self.registry() else { return String::new() };
        let all = registry.versions(name, cache).unwrap_or_default();
        let list: Vec<String> = all.iter().take(SHOWN).map(|(v, yanked)| format!("{}{}", v, if *yanked { " (yanked)" } else { "" })).collect();
        let more = if all.len() > SHOWN { format!(" and {} older ones", all.len() - SHOWN) } else { String::new() };
        format!("the registry has {}{}", list.join(", "), more)
    }
}

/// What an argument of `saanru install` means, and whether it leaves the version open.
fn argument(text: &str, project: &Project, sources: &mut Sources) -> Result<(Dependency, bool), String> {
    let dep = |alias: String, from| Dependency { alias, package: None, from, line: 0 };
    let base = fs::canonicalize(&project.dir).map_err(|e| format!("cannot read {}: {}", project.dir.display(), e))?;
    let from_project = |path: &str| {
        let full = fs::canonicalize(path).map_err(|_| format!("there is no folder {}", path))?;
        crate::lock::relative(&base, &full)
    };
    let is_repository = |t: &str| git::is_url(t) || git::is_bare(Path::new(t));
    let split = text.rsplit_once('#').filter(|(head, _)| is_repository(head));
    let (address, commit) = split.map_or((text, None), |(head, name)| (head, Some(name)));
    if is_repository(address) {
        let url = if git::is_url(address) { address.to_string() } else { from_project(address)? };
        let full = if git::is_url(address) { url.clone() } else { project.dir.join(&url).display().to_string() };
        let at = match commit {
            Some(name) => sources.cache.repo(&full)?.guess(name)?,
            None => GitRef::Newest,
        };
        let this = sources.repository(&url, &at, &project.dir)?;
        return Ok((dep(sources.these[this].name.clone(), Origin::Git { url, at }), false));
    }
    if text.starts_with('.') || text.contains(['/', '\\']) {
        let path = from_project(text)?;
        if path.is_empty() {
            return Err("a package cannot depend on itself".to_string());
        }
        let file = Path::new(text).join(MANIFEST_FILE);
        let own = if file.is_file() { manifest::load(&file).map_err(|e| format!("{}: {}", text, e))?.name } else { None };
        let folder = Path::new(&path).file_name().unwrap_or_default().to_string_lossy().to_string();
        let name = own.unwrap_or(folder).replace('-', "_");
        if !super::is_module_name(&name) {
            return Err(format!("`mod {};` cannot be written for the package in {}; give it another `name` in its `saanru.toml`", name, text));
        }
        return Ok((dep(name, Origin::Path(path)), false));
    }
    let (name, requirement) = text.split_once('@').map_or((text, None), |(n, r)| (n, Some(r)));
    package_name(name)?;
    let from = requirement.map_or_else(|| Ok(Requirement::any()), Requirement::parse)?;
    Ok((dep(name.to_string(), Origin::Registry(from)), requirement.is_none()))
}

pub fn install(args: &[String], offline: bool) -> Result<(), String> {
    if args.is_empty() && manifest::find(Path::new(".")).is_none() && crate::packages::has_any(Path::new(".")) {
        return crate::packages::restore_all(Path::new("."), offline);
    }
    let project = Project::open()?;
    let m = project.parse(&project.text)?;
    let mut sources = project.sources(&m, &|_| false, offline)?;
    let mut text = project.text.clone();
    let mut any = Vec::new();
    for arg in args {
        let (dep, any_version) = argument(arg, &project, &mut sources)?;
        if any_version {
            if m.deps.iter().any(|d| d.alias == dep.alias) {
                continue;
            }
            any.push(dep.alias.clone());
        }
        text = edit::set(&text, &dep.alias, &edit::value(&dep))?;
    }
    project.change(&text, &any, &mut sources, args.is_empty())
}

pub fn remove(names: &[String], offline: bool) -> Result<(), String> {
    if names.is_empty() {
        return Err("`saanru remove` needs the name of a package, as in `saanru remove router`".to_string());
    }
    let project = Project::open()?;
    let m = project.parse(&project.text)?;
    let mut text = project.text.clone();
    for name in names {
        if !m.deps.iter().any(|d| d.alias == *name) {
            let used = project.lock.iter().flatten().any(|l| l.name == *name);
            let near = crate::suggest::closest(name, m.deps.iter().map(|d| d.alias.as_str()));
            let hint = match near.first() {
                _ if used => "; another package needs it".to_string(),
                Some(n) => format!("; did you mean `{}`?", n),
                None => String::new(),
            };
            return Err(format!("saanru.toml has no dependency `{}`{}", name, hint));
        }
        text = edit::remove(&text, name)?;
    }
    let mut sources = project.sources(&m, &|_| false, offline)?;
    project.change(&text, &[], &mut sources, false)
}

pub fn update(names: &[String], offline: bool) -> Result<(), String> {
    let project = Project::open()?;
    let m = project.parse(&project.text)?;
    let locked = project.lock.as_deref().unwrap_or_default();
    let mut packages = HashSet::new();
    for name in names {
        let package = m.deps.iter().find(|d| d.alias == *name).map_or(name.as_str(), Dependency::package);
        let Some(l) = locked.iter().find(|l| l.name == *package) else {
            let near = crate::suggest::closest(name, locked.iter().map(|l| l.name.as_str()));
            let hint = near.first().map_or_else(|| "`saanru install` adds one".to_string(), |n| format!("did you mean `{}`?", n));
            return Err(format!("this project uses no package `{}`; {}", name, hint));
        };
        packages.insert(l.name.clone());
    }
    let mut sources = project.sources(&m, &|name| packages.is_empty() || packages.contains(name), offline)?;
    project.change(&project.text, &[], &mut sources, false)
}

/// Lists the packages of which the name or the description has all words of `text`.
pub fn search(text: &str, offline: bool, json: bool) -> Result<(), String> {
    let project = here().ok();
    let m = project.as_ref().map(|dir| manifest::load(&dir.join(MANIFEST_FILE))).transpose().map_err(|e| e.to_string())?;
    let at = location(m.and_then(|m| m.registry).as_deref(), None, project.as_deref().unwrap_or(Path::new(".")))?;
    let mut cache = Cache::new(offline)?;
    let mut registry = Registry::open(at, &mut cache, false)?;
    let names = registry.names(&mut cache)?;
    registry.load_all(&mut cache)?;
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    let mut found = Vec::new();
    for name in names {
        // One that is broken is no reason to hide the others.
        let Ok(versions) = registry.versions(&name, &mut cache) else { continue };
        let Some((version, _)) = versions.into_iter().find(|(_, yanked)| !yanked) else { continue };
        let Ok(m) = registry.manifest(&name, &version, &mut cache) else { continue };
        let description = m.description.unwrap_or_default();
        let all = format!("{} {}", name, description.to_lowercase());
        if words.iter().all(|w| all.contains(w.as_str())) {
            found.push((name, version.to_string(), description));
        }
    }
    if json {
        let q = crate::json_str;
        found.iter().for_each(|(n, v, d)| println!("{{\"name\":{},\"version\":{},\"description\":{}}}", q(n), q(v), q(d)));
        return Ok(());
    }
    let names = found.iter().map(|p| p.0.len()).max().unwrap_or(0);
    let versions = found.iter().map(|p| p.1.len()).max().unwrap_or(0);
    for (name, version, description) in &found {
        // What somebody else wrote must not move the cursor or change colors.
        let description = description.replace(char::is_control, " ");
        println!("{}", format!("{:names$}  {:versions$}  {}", name, version, description).trim_end());
    }
    if found.is_empty() {
        let what = if words.is_empty() { String::new() } else { format!(" with `{}` in its name or description", text) };
        println!("no package{} in {}", what, registry.at.shown);
    }
    Ok(())
}
