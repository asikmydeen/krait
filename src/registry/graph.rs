//! The packages of a project as they are on disk, for everything that reads a program. It
//! writes nothing and needs no network: what is missing is for `saanru install`.

use super::lock::{self, Locked, Source};
use crate::link::{Link, Linked};
use crate::loader::seen;
use crate::manifest::{self, Dependency, Manifest, Origin, MANIFEST_FILE};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Where a project has the packages that are not in a folder of their own.
pub const INSTALLED: &str = ".saanru/packages";

pub struct Package {
    pub name: String,
    pub dir: PathBuf,
    /// What `mod NAME;` leads to in this package, as an index into `Graph::packages`.
    pub deps: Vec<(String, usize)>,
    pub link: Link,
    pub effects: Option<Vec<String>>,
    pub requires: Vec<String>,
    pub exports: Option<std::collections::BTreeSet<String>>,
    /// The CSS files for its `ui { }`, each with the line of its `saanru.toml` that names it.
    pub styles: Vec<(PathBuf, usize)>,
    /// Whether the first of them is what `saanru ui css` writes.
    pub has_tailwind: bool,
    /// The folder with its icons, and the line that names it.
    pub icons: Option<(PathBuf, usize)>,
}

/// The first is the project itself. Without a `saanru.toml` it is the only one.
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
        Problem { file: m.dir.join(MANIFEST_FILE), line, msg }
    }
}

/// The folder whose lock and whose `.saanru` count for the package in `dir`. An installed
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
        return Ok(Graph { packages: vec![Package { name: String::new(), dir: PathBuf::new(), deps: Vec::new(), link: Link::default(), effects: None, requires: Vec::new(), exports: None, styles: Vec::new(), has_tailwind: false, icons: None }] });
    };
    let dir = path.parent().unwrap_or(Path::new("."));
    let project = project(dir).to_path_buf();
    let root = load(&path, if project == dir { manifest::load_own } else { manifest::load })?;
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
    walk.sources_are_there()?;
    walk.one_of_each()?;
    walk.service_grants()?;
    Ok(Graph { packages: walk.packages })
}

fn load(path: &Path, read: fn(&Path) -> Result<Manifest, manifest::Error>) -> Result<Manifest, Problem> {
    seen::note(path);
    read(path).map_err(|e| Problem { file: path.to_path_buf(), line: e.line, msg: e.msg })
}

struct Walk {
    project: PathBuf,
    /// An error only counts for a project that needs the lock.
    lock: Result<Option<Vec<Locked>>, String>,
    packages: Vec<Package>,
    manifests: Vec<Manifest>,
    by_dir: HashMap<PathBuf, usize>,
}

/// A package lookup depends on the directory's target even when another alias already
/// loaded it and no files below this spelling of the path will be opened.
fn package_dir(dir: &Path) -> PathBuf {
    crate::watch::note(dir);
    crate::watch::canonical(dir)
}

impl Walk {
    fn add(&mut self, name: String, m: Manifest) -> usize {
        let at = self.packages.len();
        self.by_dir.insert(package_dir(&m.dir), at);
        self.packages.push(Package { name, dir: m.dir.clone(), deps: Vec::new(), link: m.link.clone(), effects: m.effects.clone(),
            requires: m.requires.clone(), exports: m.exports.clone(),
            styles: m.styles.iter().map(|(f, line)| (m.dir.join(f), *line)).collect(), has_tailwind: m.tailwind.is_some(),
            icons: m.icons.as_ref().map(|(f, line)| (m.dir.join(f), *line)) });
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
            return Err(problem(self, format!("`{}` is not installed; run `saanru install`", dep.alias)));
        };
        if let Origin::Registry(wanted) = &dep.from {
            if !locked.number().is_some_and(|v| wanted.fits(&v)) {
                let msg = format!("`{}` {} is in {}, and `{}` is wanted here; run `saanru install`", locked.name, locked.version, lock::FILE, wanted);
                return Err(problem(self, msg));
            }
        }
        if let Source::Path(path) = &locked.source {
            return self.folder(self.project.join(path), &locked.name);
        }
        let dir = self.project.join(INSTALLED).join(locked.folder());
        if let Some(at) = self.by_dir.get(&package_dir(&dir)) {
            return Ok(*at);
        }
        let seal = seal(&dir);
        seen::note(&seal);
        seen::note(&dir.join(MANIFEST_FILE));
        if crate::watch::read_to_string(&seal).ok() != locked.sha256 || !crate::watch::is_file(&dir.join(MANIFEST_FILE)) {
            return Err(problem(self, format!("`{}` {} is not installed; run `saanru install`", locked.name, locked.version)));
        }
        let m = load(&dir.join(MANIFEST_FILE), manifest::load)?;
        Ok(self.add(locked.name, m))
    }

    /// The package in a folder, which need not have a manifest, nor even be there: that
    /// matters when a `mod` asks for it.
    fn folder(&mut self, dir: PathBuf, name: &str) -> Result<usize, Problem> {
        if let Some(at) = self.by_dir.get(&package_dir(&dir)) {
            return Ok(*at);
        }
        let path = dir.join(MANIFEST_FILE);
        let m = if seen::exists(&path) {
            load(&path, manifest::load)?
        } else {
            manifest::parse("", &path).map_err(|e| Problem { file: path.clone(), line: e.line, msg: e.msg })?
        };
        Ok(self.add(m.name.clone().unwrap_or_else(|| name.to_string()), m))
    }

    /// Also those for another system: whoever writes the name should hear of a mistake in it.
    fn sources_are_there(&self) -> Result<(), Problem> {
        for m in &self.manifests {
            if let Some((file, line)) = m.link.sources().find(|(f, _)| !seen::exists(&m.dir.join(f))) {
                return Err(Problem::new(m, *line, format!("cannot find `{file}`, which `sources` in `[link]` names")));
            }
        }
        Ok(())
    }

    /// What a dependency requires has to be granted even if its code does not use it now.
    fn service_grants(&self) -> Result<(), Problem> {
        for (at, root) in self.manifests.iter().enumerate() {
            let Some(allowed) = &root.effects else { continue };
            let mut seen = HashSet::new();
            let mut todo = vec![at];
            while let Some(i) = todo.pop() {
                if !seen.insert(i) { continue; }
                if let Some(service) = self.manifests[i].requires.iter().find(|s| !allowed.contains(s)) {
                    let name = self.packages[i].name.as_str();
                    return Err(Problem::new(root, 0, format!("package `{name}` requires service `{service}`; grant it in [capabilities].allow or select a dependency without that requirement")));
                }
                todo.extend(self.packages[i].deps.iter().map(|(_, j)| *j));
            }
        }
        Ok(())
    }

    /// A package that is there twice would have two types of each name. A project that has
    /// all its packages in folders decides on their names itself.
    fn one_of_each(&self) -> Result<(), Problem> {
        let installed = |p: &Package| p.dir.parent().is_some_and(|d| d.ends_with(INSTALLED));
        let taken: HashSet<&str> = self.packages[1..].iter().filter(|p| installed(p)).map(|p| p.name.as_str()).collect();
        match self.packages[1..].iter().find(|p| !installed(p) && taken.contains(p.name.as_str())) {
            Some(p) => {
                let msg = format!("`{}` is in {} and also installed from elsewhere; run `saanru install`", p.name, p.dir.display());
                Err(Problem::new(&self.manifests[0], 0, msg))
            }
            None => Ok(()),
        }
    }
}

impl Graph {
    /// A shortest dependency path, keeping the alias chosen on each edge. Graph::of
    /// has already resolved lock versions and checked package names.
    pub fn why(&self, target: &str) -> Option<Vec<String>> {
        let mut parents: Vec<Option<(usize, &str)>> = vec![None; self.packages.len()];
        let mut queue = std::collections::VecDeque::from([0usize]);
        while let Some(from) = queue.pop_front() {
            let mut edges: Vec<_> = self.packages[from].deps.iter().collect();
            edges.sort();
            for (alias, to) in edges {
                let package = &self.packages[*to];
                if package.name == target || alias == target {
                    let mut path = vec![Self::edge_label(alias, &package.name)];
                    let mut at = from;
                    while let Some((prev, edge)) = parents[at] {
                        path.push(Self::edge_label(edge, &self.packages[at].name));
                        at = prev;
                    }
                    let root = &self.packages[0].name;
                    path.push(if root.is_empty() { "project".into() } else { root.clone() });
                    path.reverse();
                    return Some(path);
                }
                if *to != 0 && parents[*to].is_none() {
                    parents[*to] = Some((from, alias.as_str()));
                    queue.push_back(*to);
                }
            }
        }
        None
    }

    fn edge_label(alias: &str, name: &str) -> String {
        if alias == name { name.to_owned() } else { format!("{alias} ({name})") }
    }

    /// What a program is linked with on a Mac, or else on Linux: `[link]` of the project, and of the packages of
    /// which the program has a file.
    pub fn linked(&self, apple: bool) -> Linked {
        let files = crate::ast::module_files();
        let used = |p: &Package| files.iter().any(|f| Path::new(f).starts_with(&p.dir));
        let mut linked = Linked::new(apple);
        for (at, p) in self.packages.iter().enumerate().filter(|(at, p)| *at == 0 || used(p)) {
            linked.add(&p.name, &p.dir, &p.link, at == 0);
        }
        linked
    }
}

/// The name and the folder of every package that the project in `root` uses, also through
/// others, sorted.
pub fn installed(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    if !root.join(MANIFEST_FILE).is_file() {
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
