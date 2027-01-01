//! Repositories of packages, fetched with the program `git` into the cache folder.
//!
//! A repository in the cache is bare and has one commit without its history. Of the files
//! it gets only those that somebody asked for, by their hashes (a partial clone). They are
//! read from the object store and never checked out, so that no filter, attribute, line
//! ending or symbolic link of the repository or of this system comes between.

use super::files::{self, Files};
use crate::lock::sha256;
use crate::manifest::GitRef;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NO_NETWORK: &str = "nothing may be fetched; leave out `--offline` and `SAANRU_OFFLINE`";

/// The cache folder, for this process alone from the first repository on.
pub struct Cache {
    pub offline: bool,
    root: PathBuf,
    lock: Option<File>,
    repos: HashMap<String, Repo>,
}

pub struct Repo {
    dir: PathBuf,
    url: String,
    offline: bool,
    /// The objects that are here, once somebody asked.
    here: Option<HashSet<String>>,
    /// The commits that this run has fetched, by what was asked for.
    fetched: HashMap<String, String>,
}

/// A file in a commit.
#[derive(Clone, Debug)]
pub struct Blob {
    pub path: String,
    pub id: String,
    /// Whether it is a file, and no symbolic link or repository inside of this one.
    pub is_file: bool,
}

/// Whether `text` is the address of a git repository, and no folder.
pub fn is_url(text: &str) -> bool {
    let scp = |(host, _): (&str, &str)| host.contains('@') && !host.contains(['/', '\\']);
    text.contains("::") || text.contains("://") || text.split_once(':').is_some_and(scp)
}

/// Whether the folder is a repository without a working tree, as `git init --bare` makes it.
pub fn is_bare(dir: &Path) -> bool {
    dir.join("HEAD").is_file() && dir.join("objects").is_dir()
}

/// What git gets for `url`: a folder on this machine is a `file:` address too, or git would
/// copy all of it.
fn address(url: &str) -> String {
    if is_url(url) {
        return url.to_string();
    }
    let full = fs::canonicalize(url).unwrap_or_else(|_| PathBuf::from(url));
    let text = full.to_string_lossy().replace('\\', "/").replace('%', "%25");
    // Windows begins a full path with `\\?\`, which git does not know.
    let text = text.trim_start_matches("//?/");
    format!("file://{}{}", if text.starts_with('/') { "" } else { "/" }, text)
}

/// `git` in the folder `dir`: without the settings of a hook that may have started us, and
/// without questions when nobody can answer them.
pub fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_NAMESPACE"] {
        cmd.env_remove(name);
    }
    if std::env::var_os("GIT_ALLOW_PROTOCOL").is_none() {
        // `ext::` runs a program, and an address can come from a package.
        cmd.env("GIT_ALLOW_PROTOCOL", "file:git:http:https:ssh");
    }
    cmd.env("GIT_LITERAL_PATHSPECS", "1").arg("-C").arg(dir);
    cmd.args(["-c", "core.hooksPath=/dev/null", "-c", "gc.auto=0", "-c", "maintenance.auto=false"]);
    if !std::io::stdin().is_terminal() {
        cmd.env("GIT_TERMINAL_PROMPT", "0").args(["-c", "credential.interactive=false"]);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}

fn no_git(e: std::io::Error) -> String {
    if e.kind() != std::io::ErrorKind::NotFound {
        return format!("cannot run `git`: {}", e);
    }
    let how = if cfg!(target_os = "macos") {
        "install it with `xcode-select --install`"
    } else if cfg!(windows) {
        "install it from https://git-scm.com"
    } else {
        "install the package `git` of this system"
    };
    format!("there is no `git` on the PATH, and it fetches the packages; {}", how)
}

/// Runs git, with `input` if it reads any. The error is what git says.
fn run(mut cmd: Command, input: Option<&[u8]>) -> Result<Vec<u8>, String> {
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().map_err(no_git)?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        // When git stops early, what it says is the better message. The commands that get
        // an input write nothing before they have read it.
        let _ = stdin.write_all(text);
    }
    let out = child.wait_with_output().map_err(no_git)?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = said.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("hint:") && !l.starts_with("warning:")).collect();
    Err(if lines.is_empty() { format!("`git` failed with {}", out.status) } else { format!("git says: {}", lines.join(" ")) })
}

fn line(out: Vec<u8>) -> String {
    String::from_utf8_lossy(&out).trim_end().to_string()
}

fn is_hash(text: &str) -> bool {
    text.len() >= 4 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Makes a repository without anything in it.
pub fn init(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("cannot write {}: {}", dir.display(), e))?;
    let mut cmd = git(dir);
    cmd.args(["init", "-q", "--bare", "--template="]);
    run(cmd, None).map(|_| ())
}

fn init_from(dir: &Path, url: &str) -> Result<(), String> {
    init(dir)?;
    let mut cmd = git(dir);
    cmd.args(["config", "remote.origin.url", &address(url)]);
    run(cmd, None).map(|_| ())
}

impl Cache {
    pub fn new(offline: bool) -> Result<Cache, String> {
        let root = crate::cache::root().ok_or("there is no cache folder; set `HOME` or `SAANRU_CACHE`")?.join("registry");
        // git gets it from another folder.
        let root = std::path::absolute(&root).map_err(|e| format!("cannot find {}: {}", root.display(), e))?;
        Ok(Cache { offline, root, lock: None, repos: HashMap::new() })
    }

    /// The repository at `url`, which has nothing in it if this is the first time.
    pub fn repo(&mut self, url: &str) -> Result<&mut Repo, String> {
        if self.lock.is_none() {
            let denied = |e: std::io::Error| format!("cannot write the cache in {}: {}; `SAANRU_CACHE` sets another place", self.root.display(), e);
            crate::cache::private_dir(&self.root).map_err(denied)?;
            self.lock = Some(lock(&self.root.join("lock")).map_err(denied)?);
        }
        if !self.repos.contains_key(url) {
            let dir = self.root.join(&sha256(address(url).as_bytes())[..32]);
            if !is_bare(&dir) {
                if self.offline {
                    return Err(format!("{} is not in the cache, and {}", url, NO_NETWORK));
                }
                // Whoever is interrupted here leaves no half a repository behind.
                let new = self.root.join("new");
                let _ = fs::remove_dir_all(&new);
                init_from(&new, url)?;
                let _ = fs::remove_dir_all(&dir);
                fs::rename(&new, &dir).map_err(|e| format!("cannot write {}: {}", dir.display(), e))?;
            }
            // We have the lock, so these are of a run that was killed.
            for name in ["shallow.lock", "config.lock", "packed-refs.lock"] {
                let _ = fs::remove_file(dir.join(name));
            }
            self.repos.insert(url.to_string(), Repo::at(dir, url, self.offline));
        }
        Ok(self.repos.get_mut(url).expect("made above"))
    }

    /// A new clone for `saanru publish`, which stays when the push is refused.
    pub fn clone(&mut self, url: &str, name: &str) -> Result<Repo, String> {
        self.repo(url)?;
        let dir = self.root.join(name);
        let _ = fs::remove_dir_all(&dir);
        let mut cmd = git(&self.root);
        cmd.args(["clone", "-q", "--bare", "--depth=1", "--filter=blob:none", "--no-tags", "--template=", "--"]).arg(address(url)).arg(&dir);
        run(cmd, None).map_err(|e| format!("cannot clone {}: {}", url, e))?;
        Ok(Repo::at(dir, url, self.offline))
    }
}

/// Opens the file and waits until no other process has it.
pub fn lock(path: &Path) -> std::io::Result<File> {
    let file = File::options().create(true).truncate(false).write(true).open(path)?;
    if file.try_lock().is_err() {
        eprintln!("note: waiting for another `saanru` to finish");
        file.lock()?;
    }
    Ok(file)
}

impl Repo {
    fn at(dir: PathBuf, url: &str, offline: bool) -> Repo {
        Repo { dir, url: url.to_string(), offline, here: None, fetched: HashMap::new() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn git(&self, args: &[&str]) -> Command {
        let mut cmd = git(&self.dir);
        if self.offline {
            // An object that is not here is an error, and no reason to ask for it.
            cmd.env("GIT_NO_LAZY_FETCH", "1").env("GIT_ALLOW_PROTOCOL", "none");
        }
        cmd.args(args);
        cmd
    }

    fn run(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        run(self.git(args), None)
    }

    fn fetch(&mut self, more: &[&str], refs: &[String], input: Option<&[u8]>) -> Result<(), String> {
        self.here = None;
        let mut cmd = self.git(&["-c", "fetch.negotiationAlgorithm=noop", "fetch", "-q", "--force", "--no-tags", "--no-write-fetch-head"]);
        cmd.args(["--no-recurse-submodules", "--filter=blob:none"]).args(more).args(["--", "origin"]).args(refs);
        run(cmd, input).map(|_| ()).map_err(|e| format!("cannot fetch {}: {}", self.url, e))
    }

    /// The commit that the reference `name` of this repository leads to.
    fn known(&self, name: &str) -> Option<String> {
        self.run(&["rev-parse", "-q", "--verify", &format!("{}^{{commit}}", name)]).ok().map(line).filter(|c| !c.is_empty())
    }

    /// The commit that `at` means, asking the repository unless `cached` is good enough.
    pub fn commit(&mut self, at: &GitRef, cached: bool) -> Result<String, String> {
        let (key, name) = at.key().unwrap_or(("newest", "HEAD"));
        let kept = format!("refs/saanru/{}/{}", key, &sha256(name.as_bytes())[..16]);
        if let Some(commit) = self.fetched.get(&kept) {
            return Ok(commit.clone());
        }
        if cached || self.offline {
            if let Some(commit) = self.known(&kept) {
                return Ok(commit);
            }
            if self.offline {
                return Err(format!("{} of {} is not in the cache, and {}", at, self.url, NO_NETWORK));
            }
        }
        let from = match at {
            GitRef::Newest => "HEAD".to_string(),
            GitRef::Tag(t) => format!("refs/tags/{}", t),
            GitRef::Branch(b) => format!("refs/heads/{}", b),
            GitRef::Rev(r) if is_hash(r) => r.clone(),
            GitRef::Rev(r) => return Err(format!("`{}` is not the hash of a commit; for a tag write `tag`, for a branch `branch`", r)),
        };
        if let GitRef::Rev(_) = at {
            let commit = self.revision(&from)?;
            self.run(&["update-ref", &kept, &commit])?;
        } else {
            self.fetch(&["--depth=1"], &[format!("+{}:{}", from, kept)], None).map_err(|said| self.why_not(at, said))?;
        }
        let commit = self.known(&kept).ok_or_else(|| format!("{} of {} is no commit", at, self.url))?;
        self.fetched.insert(kept, commit.clone());
        Ok(commit)
    }

    /// A commit by its hash, or by the start of it. Most servers give a commit by its hash;
    /// for the others all of the history has to come, without the files.
    fn revision(&mut self, hash: &str) -> Result<String, String> {
        let exact = [40, 64].contains(&hash.len());
        if exact && self.has(hash)? {
            return Ok(hash.to_string());
        }
        if self.offline {
            return Err(format!("commit {} of {} is not in the cache, and {}", hash, self.url, NO_NETWORK));
        }
        if exact && self.fetch(&["--depth=1"], &[format!("+{}:refs/saanru/commit/{}", hash, hash)], None).is_ok() {
            return Ok(hash.to_string());
        }
        let all = ["+refs/heads/*:refs/saanru/heads/*", "+refs/tags/*:refs/saanru/tags/*"].map(String::from);
        let shallow = self.dir.join("shallow").exists();
        self.fetch(if shallow { &["--unshallow"] } else { &[] }, &all, None)?;
        // From the list, since git would ask the server for a commit that is not here.
        let commits = line(self.run(&["rev-list", "--all"])?);
        let mut found = commits.lines().filter(|c| c.starts_with(hash));
        match (found.next(), found.next()) {
            (Some(commit), None) => Ok(commit.to_string()),
            (None, _) => Err(format!("{} has no commit `{}`", self.url, hash)),
            (Some(_), Some(_)) => Err(format!("several commits of {} begin with `{}`; write more of it", self.url, hash)),
        }
    }

    /// Makes sure that the commit which a lock names is here.
    pub fn need(&mut self, commit: &str) -> Result<(), String> {
        self.revision(commit).map(|_| ())
    }

    /// The tag, branch or commit that `name` is, in this order.
    pub fn guess(&self, name: &str) -> Result<GitRef, String> {
        let refs = self.remote_refs()?;
        let has = |kind: &str| refs.lines().filter_map(|l| l.split_once('\t')).any(|(_, r)| r.strip_prefix(kind) == Some(name));
        if has("refs/tags/") {
            return Ok(GitRef::Tag(name.to_string()));
        }
        if has("refs/heads/") {
            return Ok(GitRef::Branch(name.to_string()));
        }
        if is_hash(name) {
            return Ok(GitRef::Rev(name.to_string()));
        }
        Err(format!("{} has no tag or branch `{}`", self.url, name))
    }

    /// A line for each branch and tag over there; nothing if the repository is empty.
    pub fn remote_refs(&self) -> Result<String, String> {
        if self.offline {
            return Err(format!("cannot ask {} for its branches: {}", self.url, NO_NETWORK));
        }
        self.run(&["ls-remote", "--", "origin"]).map(line).map_err(|e| format!("cannot reach {}: {}", self.url, e))
    }

    /// Why nothing came: the address may be right, and what was asked for not there.
    fn why_not(&self, at: &GitRef, said: String) -> String {
        match self.remote_refs() {
            Ok(refs) if refs.is_empty() => format!("{} is empty", self.url),
            Ok(_) if *at != GitRef::Newest => format!("{} has no {}", self.url, at),
            _ => said,
        }
    }

    fn has(&mut self, id: &str) -> Result<bool, String> {
        if self.here.is_none() {
            // The only question about objects that git answers without fetching them.
            let out = self.run(&["cat-file", "--batch-all-objects", "--batch-check=%(objectname)"])?;
            self.here = Some(String::from_utf8_lossy(&out).lines().map(str::to_string).collect());
        }
        Ok(self.here.as_ref().is_some_and(|h| h.contains(id)))
    }

    /// The names of the folders right below `folder`.
    pub fn folders(&self, commit: &str, folder: &str) -> Result<Vec<String>, String> {
        let list = self.list(commit, folder, "-d")?;
        Ok(list.into_iter().filter_map(|b| b.path.rsplit('/').next().map(str::to_string)).collect())
    }

    /// All files below `folder`, with their paths from there.
    pub fn files(&self, commit: &str, folder: &str) -> Result<Vec<Blob>, String> {
        let start = if folder.is_empty() { 0 } else { folder.len() + 1 };
        let mut list = self.list(commit, folder, "-r")?;
        list.iter_mut().for_each(|b| b.path = b.path.split_off(start));
        Ok(list)
    }

    fn list(&self, commit: &str, folder: &str, which: &str) -> Result<Vec<Blob>, String> {
        let mut cmd = self.git(&["ls-tree", "-z", "--full-tree", which, commit]);
        if !folder.is_empty() {
            cmd.arg("--").arg(format!("{}/", folder));
        }
        let out = run(cmd, None)?;
        let entries = out.split(|b| *b == 0).filter(|e| !e.is_empty()).map(|entry| {
            let text = std::str::from_utf8(entry).map_err(|_| format!("a file name in {} is not UTF-8", self.url))?;
            // `100644 blob HASH<tab>PATH`
            let (about, path) = text.split_once('\t').ok_or_else(|| format!("cannot read what git says about {}", self.url))?;
            let mut about = about.split(' ');
            let is_file = about.next().is_some_and(|mode| mode.starts_with("100"));
            Ok(Blob { path: path.to_string(), id: about.nth(1).unwrap_or("").to_string(), is_file })
        });
        entries.collect()
    }

    /// Fetches those of the files that are not here, all at once.
    pub fn prefetch<'i>(&mut self, ids: impl Iterator<Item = &'i str>) -> Result<(), String> {
        let mut missing = String::new();
        for id in ids {
            if !self.has(id)? {
                missing.push_str(id);
                missing.push('\n');
            }
        }
        if missing.is_empty() {
            return Ok(());
        }
        if self.offline {
            return Err(format!("some files of {} are not in the cache, and {}", self.url, NO_NETWORK));
        }
        self.fetch(&["--stdin"], &[], Some(missing.as_bytes()))
    }

    /// The contents of the files.
    pub fn read(&mut self, blobs: &[Blob]) -> Result<Files, String> {
        self.prefetch(blobs.iter().map(|b| b.id.as_str()))?;
        let broken = |why: &dyn std::fmt::Display| format!("cannot read {}: {}", self.url, why);
        let mut cmd = self.git(&["cat-file", "--batch"]);
        cmd.stdin(Stdio::piped()).stderr(Stdio::null());
        let mut child = cmd.spawn().map_err(no_git)?;
        let mut ask = child.stdin.take().expect("piped above");
        let mut answers = BufReader::new(child.stdout.take().expect("piped above"));
        let mut found = Files::new();
        let mut total = 0;
        let mut one = |blob: &Blob| -> Result<(), String> {
            // One at a time, or both sides could wait for the other to read.
            writeln!(ask, "{}", blob.id).and_then(|_| ask.flush()).map_err(|e| broken(&e))?;
            let mut head = String::new();
            answers.read_line(&mut head).map_err(|e| broken(&e))?;
            // `HASH blob SIZE`, or `HASH missing`.
            let size = head.trim_end().rsplit_once(' ').and_then(|(_, n)| n.parse::<u64>().ok());
            let size = size.ok_or_else(|| broken(&format!("`{}` is not there", blob.path)))?;
            total += size;
            if total > files::LIMIT {
                return Err(files::too_large());
            }
            let mut bytes = vec![0; size as usize + 1];
            answers.read_exact(&mut bytes).map_err(|e| broken(&e))?;
            bytes.pop();
            found.push((blob.path.clone(), bytes));
            Ok(())
        };
        let result = blobs.iter().try_for_each(&mut one);
        drop(ask);
        drop(answers);
        let _ = child.wait();
        result.map(|_| found)
    }

    /// Commits `files` below `folder` on top of `parent`, as the branch `branch` of this
    /// repository. Nothing is checked out.
    pub fn commit_files(&self, parent: Option<&str>, folder: &str, files: &Files, message: &str, branch: &str) -> Result<(), String> {
        self.run(&["read-tree", parent.unwrap_or("--empty")])?;
        let mut index = String::new();
        for (path, bytes) in files {
            let id = line(run(self.git(&["hash-object", "-w", "--stdin"]), Some(bytes))?);
            index.push_str(&format!("100644 {}\t{}/{}\0", id, folder, path));
        }
        run(self.git(&["update-index", "-z", "--index-info"]), Some(index.as_bytes()))?;
        let tree = line(self.run(&["write-tree", "--missing-ok"])?);
        let mut args = vec!["commit-tree", "-m", message];
        args.extend(parent.into_iter().flat_map(|p| ["-p", p]));
        args.push(&tree);
        let commit = line(self.run(&args)?);
        self.run(&["update-ref", &format!("refs/heads/{}", branch), &commit]).map(|_| ())
    }

    /// The default branch of the repository that this is a clone of, and its commit. An
    /// empty repository has the name already.
    pub fn default_branch(&self) -> Result<(String, Option<String>), String> {
        let name = line(self.run(&["symbolic-ref", "--short", "HEAD"])?);
        Ok((name, self.known("HEAD")))
    }

    pub fn push(&self, branch: &str, to: &str) -> Result<(), String> {
        self.run(&["push", "-q", "--no-recurse-submodules", "--", "origin", &format!("refs/heads/{}:refs/heads/{}", branch, to)]).map(|_| ())
    }
}

/// Which of `paths` in the folder `dir` git ignores. Outside of a repository the files
/// `.gitignore` count all the same: the project may just not be in one yet.
pub fn ignored(dir: &Path, paths: &[String]) -> Result<HashSet<String>, String> {
    let mut names: Vec<u8> = Vec::new();
    paths.iter().for_each(|p| names.extend(p.bytes().chain([0])));
    let inside = git(dir).args(["rev-parse", "--is-inside-work-tree"]).output().map_err(no_git)?.status.success();
    let mut scratch = None;
    let mut cmd = git(dir);
    if !inside {
        let bare = std::env::temp_dir().join(format!("saanru-ignore-{}", std::process::id()));
        init(&bare)?;
        cmd.arg("--git-dir").arg(&bare).arg("--work-tree").arg(dir);
        scratch = Some(bare);
    }
    // The names come from the disk and not from a command line, and it wants them as they are.
    cmd.env_remove("GIT_LITERAL_PATHSPECS").args(["check-ignore", "-z", "--stdin"]).stdin(Stdio::piped());
    let answer = cmd.spawn().map_err(no_git).and_then(|mut child| {
        let mut stdin = child.stdin.take().expect("piped above");
        // From a thread: git answers while it reads.
        let writer = std::thread::spawn(move || stdin.write_all(&names));
        let out = child.wait_with_output().map_err(no_git)?;
        let _ = writer.join();
        Ok(out)
    });
    if let Some(bare) = scratch {
        let _ = fs::remove_dir_all(bare);
    }
    let out = answer?;
    // 1 is for none of them.
    if !matches!(out.status.code(), Some(0 | 1)) {
        return Err(format!("cannot ask git what it ignores: {}", String::from_utf8_lossy(&out.stderr).trim_end()));
    }
    Ok(out.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf8_lossy(p).to_string()).collect())
}
