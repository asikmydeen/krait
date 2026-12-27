//! Persistent interface reads for the library reachability pass. The checker always receives
//! a current resolved tree and recomputes types and proofs. Disk stores names and digests.
use crate::ast::{FnDecl, Item, Program};
use crate::lock::sha256;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

thread_local!(static ENABLED: Cell<bool> = const { Cell::new(false) });
pub fn enable() { ENABLED.set(true); }

const LIMIT: usize = 8 * 1024 * 1024;
const SCHEMA: &str = "krait-interface-reads-v2";

struct Record { stamp: String, reads: Vec<String> }

pub struct Index {
    path: PathBuf,
    functions: HashMap<usize, (String, String)>,
    interfaces: BTreeMap<String, Vec<String>>,
    previous: BTreeMap<String, Record>,
    next: BTreeMap<String, Record>,
    reused: usize,
}

impl Index {
    pub fn open(root: &str, program: &Program) -> Option<Self> {
        if !ENABLED.get() { return None; }
        let dir = crate::cache::root()?.join(SCHEMA);
        crate::cache::private_dir(&dir).ok()?;
        let project = Path::new(root).canonicalize().ok()?;
        // Bump the schema when the reachability read set or AST representation changes.
        let implementation = env!("CARGO_PKG_VERSION");
        let key = sha256(format!("{implementation} {SCHEMA} {project:?}").as_bytes());
        let path = dir.join(key);
        let previous = Self::load(&path).unwrap_or_default();
        let mut index = Self { path, functions: HashMap::new(), interfaces: BTreeMap::new(), previous,
            next: BTreeMap::new(), reused: 0 };
        for item in &program.items {
            match item {
                Item::Fn(f) => { index.function(f, format!("fn {}", f.name), &f.name); }
                Item::Impl { methods, ty, trait_name, .. } => {
                    for f in methods {
                        let owner = trait_name.as_ref().map_or_else(|| ty.to_string(), |tr| format!("{tr} for {ty}"));
                        let key = format!("impl {owner}::{}", f.name);
                        let member = format!(".{}", f.name);
                        let stamp = index.function(f, key, &member);
                        index.interfaces.entry(format!("{ty}::{}", f.name)).or_default().push(stamp);
                    }
                }
                Item::Struct(s) => index.interface(&s.name, item),
                Item::Enum(e) => index.interface(&e.name, item),
                Item::Trait(t) => index.interface(&t.name, item),
                Item::Const(c) => index.interface(&c.name, item),
                _ => {}
            }
        }
        index.interfaces.values_mut().for_each(|v| v.sort());
        Some(index)
    }

    fn interface(&mut self, name: &str, item: &Item) {
        self.interfaces.entry(name.to_owned()).or_default().push(sha256(format!("{item:?}").as_bytes()));
    }

    fn function(&mut self, f: &FnDecl, id: String, name: &str) -> String {
        // Resolved signatures include default type arguments. The fingerprint includes contracts
        // and the entire generic body. A change of source location may conservatively cost a hit.
        let digest = sha256(format!("{f:?}").as_bytes());
        self.functions.insert(f as *const FnDecl as usize, (id, digest.clone()));
        self.interfaces.entry(name.to_owned()).or_default().push(digest.clone());
        digest
    }

    // The read set describes lookups, including negative ones. Methods depend on every candidate
    // of that spelling; variant and associated-function lookups also consult their owner.
    fn stamp(&self, own: &str, reads: &[String]) -> String {
        let mut digest = crate::lock::Sha256::new();
        digest.update(own.as_bytes());
        for name in reads {
            digest.update(&(name.len() as u64).to_le_bytes());
            digest.update(name.as_bytes());
            for key in std::iter::once(name.as_str()).chain(name.rsplit_once("::").map(|(owner, _)| owner)) {
                if let Some(candidates) = self.interfaces.get(key) {
                    digest.update(&(candidates.len() as u64).to_le_bytes());
                    for candidate in candidates { digest.update(candidate.as_bytes()); }
                } else { digest.update(&0u64.to_le_bytes()); }
            }
        }
        digest.finish()
    }

    pub fn reads(&mut self, f: &FnDecl, out: &mut Vec<String>, scan: fn(&FnDecl, &mut Vec<String>)) {
        let Some((id, own)) = self.functions.get(&(f as *const FnDecl as usize)) else { scan(f, out); return };
        let id = id.clone();
        if let Some(previous) = self.previous.remove(&id) {
            if self.stamp(own, &previous.reads) == previous.stamp {
                out.extend(previous.reads.iter().cloned());
                self.next.insert(id, previous);
                self.reused += 1;
                return;
            }
        }
        let mut reads = Vec::new();
        scan(f, &mut reads);
        out.extend(reads.iter().cloned());
        let stamp = self.stamp(own, &reads);
        self.next.insert(id, Record { stamp, reads });
    }

    fn load(path: &Path) -> Option<BTreeMap<String, Record>> {
        let f = fs::File::open(path).ok()?;
        if f.metadata().ok()?.len() > LIMIT as u64 { return None; }
        let mut text = String::new();
        f.take(LIMIT as u64 + 1).read_to_string(&mut text).ok()?;
        if text.len() > LIMIT { return None; }
        let (checksum, body) = text.split_once('\n')?;
        if sha256(body.as_bytes()) != checksum { return None; }
        let mut all = BTreeMap::new();
        for line in body.lines() {
            let mut fields = line.split('\t');
            let id = fields.next()?.to_owned();
            let stamp = fields.next()?.to_owned();
            if id.is_empty() || stamp.len() != 64 || !stamp.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
            let reads = fields.map(str::to_owned).collect();
            if all.insert(id, Record { stamp, reads }).is_some() { return None; }
        }
        Some(all)
    }

    pub fn save(self) {
        let mut body = String::new();
        for (id, record) in &self.next {
            if std::iter::once(id).chain(&record.reads).any(|s| s.contains(['\t', '\n', '\r'])) { continue; }
            body.push_str(id);
            body.push('\t'); body.push_str(&record.stamp);
            for r in &record.reads { body.push('\t'); body.push_str(r); }
            body.push('\n');
            if body.len() + 65 > LIMIT { return; }
        }
        if std::env::var_os("KRAIT_DEBUG").is_some() {
            eprintln!("[incremental] reused {} of {} declaration read sets", self.reused, self.next.len());
        }
        if self.reused == self.next.len() && self.previous.is_empty() { return; }
        let tmp = self.path.with_extension(format!("{}.tmp", std::process::id()));
        let Ok(mut f) = fs::File::create_new(&tmp) else { return };
        let complete = writeln!(f, "{}", sha256(body.as_bytes())).and_then(|_| f.write_all(body.as_bytes())).is_ok();
        drop(f);
        if complete { let _ = fs::rename(&tmp, &self.path); }
        let _ = fs::remove_file(tmp);
    }
}
