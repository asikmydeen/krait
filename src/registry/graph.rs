//! The packages of a project as they are on disk, for everything that reads a program. It
//! writes nothing and needs no network: what is missing is for `krait install`.

use super::lock::{self, Locked, Source};
use crate::loader::seen;
use crate::manifest::{self, Dependency, Manifest, Origin};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Where a project has the packages that are not in a folder of their own.
pub const INSTALLED: &str = ".krait/packages";

pub struct Package {
    pub name: String,
    pub dir: PathBuf,
    /// What `mod NAME;` leads to in this package, as an index into `Graph::packages`.
    pub deps: Vec<(String, usize)>,
    pub links: Vec<String>,
}

/// The first is the project itself. Without a `krait.toml` it is the only one.
pub struct Graph {
    pub packages: Vec<Package>,
}

/// Why a program cannot be read yet, and where it says that it needs what is missing.
pub struct Problem {
    pub file: PathBuf,
    pub line: usize,
    pub msg: String,
}

impl Problem {
    fn new(m: &Manifest, line: usize, msg: String) -> Problem {
        Problem { file: m.dir.join("krait.toml"), line, msg }
    }
}

/// The folder whose lock and whose `.krait` count for the package in `dir`. An installed
/// package that somebody opens in an editor belongs to the project around it.
pub fn project(dir: &Path) -> &Path {
    match dir.parent() {
        Some(p) if p.ends_with(INSTALLED) => p.parent().and_then(Path::parent).unwrap_or(dir),
        _ => dir,
    }
}

/// The file next to an installed package that says which one it is. The version in its
/// name is not enough: a branch moves on and keeps it.
pub fn seal(installed: &Path) -> PathBuf {
    let mut name = installed.file_name().unwrap_or_default().to_os_string();
    name.push(".sha256");
    installed.with_file_name(name)
}

/// The packages that the program in `file` can use.
pub fn of(file: &Path) -> Result<Graph, Problem> {
    let Some(path) = manifest::find(file) else {
        return Ok(Graph { packages: vec![Package { name: String::new(), dir: PathBuf::new(), deps: Vec::new(), links: Vec::new() }] });
    };
    let root = load(&path)?;
    let project = project(&root.dir).to_path_buf();
    let lock = lock::read(&project);
    let mut walk = Walk { project, lock, packages: Vec::new(), manifests: Vec::new(), by_dir: HashMap::new() };
    let name = root.name.clone().unwrap_or_default();
    walk.add(name, root);
    let mut next = 0;
    while next < walk.packages.len() {
        for dep in walk.manifests[next].deps.clone() {
            let to = walk.find(next, &dep)?;
            walk.packages[next].deps.push((dep.alias, to));
        }
        next += 1;
    }
    walk.one_of_each()?;
    Ok(Graph { packages: walk.packages })
}

fn load(path: &Path) -> Result<Manifest, Problem> {
    seen::note(path);
    manifest::load(path).map_err(|e| Problem { file: path.to_path_buf(), line: e.line, msg: e.msg })
}

struct Walk {
    project: PathBuf,
    /// An error only counts for a project that needs the lock.
    lock: Result<Option<Vec<Locked>>, String>,
    packages: Vec<Package>,
    manifests: Vec<Manifest>,
    by_dir: HashMap<PathBuf, usize>,
}

impl Walk {
    fn add(&mut self, name: String, m: Manifest) -> usize {
        let at = self.packages.len();
        let dir = std::fs::canonicalize(&m.dir).unwrap_or_else(|_| m.dir.clone());
        self.by_dir.insert(dir, at);
        self.packages.push(Package { name, dir: m.dir.clone(), deps: Vec::new(), links: m.links.clone() });
        self.manifests.push(m);
        at
    }

    /// The package that `dep` of package `from` is.
    fn find(&mut self, from: usize, dep: &Dependency) -> Result<usize, Problem> {
        if let Origin::Path(path) = &dep.from {
            let dir = self.packages[from].dir.join(path);
            return self.folder(dir, dep.package());
        }
        let problem = |walk: &Walk, msg| Problem::new(&walk.manifests[from], dep.line, msg);
        let lock = match &self.lock {
            Ok(lock) => lock.as_deref().unwrap_or_default(),
            Err(why) => return Err(problem(self, why.clone())),
        };
        let locked = lock.iter().find(|l| match (&dep.from, &l.source) {
            (Origin::Git { url, at }, Source::Git { url: u, at: a, .. }) => url == u && at == a,
            (Origin::Git { .. }, _) => false,
            _ => l.name == dep.package(),
        });
        let Some(locked) = locked.cloned() else {
            return Err(problem(self, format!("`{}` is not installed; run `krait install`", dep.alias)));
        };
        if let Origin::Registry(wanted) = &dep.from {
            if !locked.number().is_some_and(|v| wanted.fits(&v)) {
                let msg = format!("`{}` {} is in {}, and `{}` is wanted here; run `krait install`", locked.name, locked.version, lock::FILE, wanted);
                return Err(problem(self, msg));
            }
        }
        if let Source::Path(path) = &locked.source {
            return self.folder(self.project.join(path), &locked.name);
        }
        let dir = self.project.join(INSTALLED).join(locked.folder());
        if let Some(at) = self.by_dir.get(&std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone())) {
            return Ok(*at);
        }
        let seal = seal(&dir);
        seen::note(&seal);
        if std::fs::read_to_string(&seal).ok() != locked.sha256 || !dir.join("krait.toml").is_file() {
            return Err(problem(self, format!("`{}` {} is not installed; run `krait install`", locked.name, locked.version)));
        }
        let m = load(&dir.join("krait.toml"))?;
        Ok(self.add(locked.name, m))
    }

    /// The package in a folder, which need not have a manifest, nor even be there: that
    /// matters when a `mod` asks for it.
    fn folder(&mut self, dir: PathBuf, name: &str) -> Result<usize, Problem> {
        if let Some(at) = self.by_dir.get(&std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone())) {
            return Ok(*at);
        }
        let path = dir.join("krait.toml");
        let m = if seen::exists(&path) {
            load(&path)?
        } else {
            manifest::parse("", &path).map_err(|e| Problem { file: path.clone(), line: e.line, msg: e.msg })?
        };
        Ok(self.add(m.name.clone().unwrap_or_else(|| name.to_string()), m))
    }

    /// A package that is there twice would have two types of each name. A project that has
    /// all its packages in folders decides on their names itself.
    fn one_of_each(&self) -> Result<(), Problem> {
        let installed = |p: &Package| p.dir.parent().is_some_and(|d| d.ends_with(INSTALLED));
        let taken: HashSet<&str> = self.packages[1..].iter().filter(|p| installed(p)).map(|p| p.name.as_str()).collect();
        match self.packages[1..].iter().find(|p| !installed(p) && taken.contains(p.name.as_str())) {
            Some(p) => {
                let msg = format!("`{}` is in {} and also installed from elsewhere; run `krait install`", p.name, p.dir.display());
                Err(Problem::new(&self.manifests[0], 0, msg))
            }
            None => Ok(()),
        }
    }
}

impl Graph {
    /// The C libraries that the packages need of which the program has a file.
    pub fn links(&self) -> Vec<String> {
        let files = crate::ast::module_files();
        let used = |p: &Package| files.iter().any(|f| Path::new(f).starts_with(&p.dir));
        let mut links = self.packages[0].links.clone();
        for link in self.packages[1..].iter().filter(|p| used(p)).flat_map(|p| &p.links) {
            if !links.contains(link) {
                links.push(link.clone());
            }
        }
        links
    }
}

/// The name and the folder of every package that the project in `root` uses, also through
/// others, sorted.
pub fn installed(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    if !root.join("krait.toml").is_file() {
        return Ok(Vec::new());
    }
    let graph = of(root).map_err(|p| match p.line {
        0 => p.msg,
        line => format!("{}:{}: {}", p.file.display(), line, p.msg),
    })?;
    let mut all: Vec<(String, PathBuf)> = graph.packages.into_iter().skip(1).map(|p| (p.name, p.dir)).collect();
    all.sort();
    Ok(all)
}
