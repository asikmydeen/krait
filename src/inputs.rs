//! The files that something in the cache was made from. It is made again when one of them is another one
//! or gone, and when there is one where none was.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Files that are this much older than the build have their time to tell them from later ones. Of others
/// the content counts too, since a second change may fall into the same tick of the clock.
const SETTLED: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Inputs {
    files: BTreeSet<PathBuf>,
    /// The frameworks of a Mac that the files are from.
    frameworks: BTreeSet<PathBuf>,
    /// How files were before the build began that may be as young as it is.
    before: BTreeMap<PathBuf, String>,
}

/// How long a file is, when it was written, and which one it is; and the last time that somebody changed it.
fn stamp(path: &Path) -> Option<(String, SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let stamp = format!("{} {}.{} {}.{} {}.{}", m.len(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec(), m.dev(), m.ino());
        let changed = Duration::new(u64::try_from(m.ctime()).ok()?, u32::try_from(m.ctime_nsec()).ok()?);
        Some((stamp, SystemTime::UNIX_EPOCH + changed))
    }
    #[cfg(not(unix))]
    {
        let modified = m.modified().ok()?;
        Some((format!("{} {modified:?}", m.len()), modified))
    }
}

fn content(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| crate::lock::sha256(&b))
}

/// When a build begins that has the folder `work`: everything written before is older. This is the clock of the
/// files, which goes on in steps of some milliseconds, and it waits for the next one.
pub fn begin(work: &Path) -> SystemTime {
    let mark = work.join("begin");
    let now = || std::fs::write(&mark, "x").ok().and_then(|_| stamp(&mark)).map(|(_, time)| time);
    let first = now();
    for _ in 0..25 {
        std::thread::sleep(Duration::from_millis(1));
        if let Some(next) = now().filter(|next| Some(*next) > first) { return next; }
    }
    // Where the steps are longer, what is as young as this may be younger.
    first.unwrap_or(SystemTime::UNIX_EPOCH)
}

/// What stands for a file that is not there.
const NONE: &str = "none";

impl Inputs {
    /// Adds a file, also one that is not there. An SDK of Apple has thousands and changes as a whole, so one file
    /// of it stands for all.
    pub fn add(&mut self, path: PathBuf) {
        let ends = |p: &&Path, end: &str| p.extension().is_some_and(|e| e == end);
        if let Some(framework) = path.ancestors().find(|p| ends(p, "framework")) {
            self.frameworks.insert(framework.to_path_buf());
        }
        let settings = path.ancestors().filter(|p| ends(p, "sdk")).last().map(|sdk| sdk.join("SDKSettings.json"));
        self.files.insert(settings.filter(|s| s.is_file()).unwrap_or(path));
    }

    /// Adds what an object was made from.
    pub fn add_all(&mut self, object: &crate::objects::Object) {
        let text = std::fs::read_to_string(&object.record).unwrap_or_default();
        lines(&text).flatten().filter(|(stamp, ..)| !stamp.is_empty()).for_each(|(_, _, path)| self.add(path.to_path_buf()));
    }

    /// A file that this process or another one made just now, and that nobody writes to: it only gives way to
    /// another.
    pub fn expect(&mut self, path: &Path) {
        self.before.extend(stamp(path).map(|(stamp, _)| (path.to_path_buf(), stamp)));
    }

    /// The files of the record, and whether it can be kept: not if one of them changed after `since`, when the
    /// build began, because nobody knows which content it saw.
    pub fn record(&self, since: SystemTime) -> (String, bool) {
        let mut out = String::new();
        let mut sure = true;
        for path in &self.files {
            let Some(name) = path.to_str().filter(|p| !p.contains(['\n', '\t'])) else {
                sure = false;
                continue;
            };
            let (stamp, hash) = match stamp(path) {
                None => (NONE.to_string(), None),
                Some((stamp, _)) if self.before.get(path) == Some(&stamp) => (stamp, None),
                Some((stamp, changed)) => {
                    sure &= changed < since;
                    (stamp, (changed + SETTLED >= since).then(|| content(path)).flatten())
                }
            };
            out.push_str(&format!("{stamp}\t{}\t{name}\n", hash.as_deref().unwrap_or("-")));
        }
        for name in self.frameworks.iter().filter_map(|p| p.to_str()) {
            out.push_str(&format!("\t-\t{name}\n"));
        }
        (out, sure)
    }
}

fn lines(text: &str) -> impl Iterator<Item = Option<(&str, &str, &Path)>> {
    text.lines().map(|l| {
        let mut parts = l.splitn(3, '\t');
        Some((parts.next()?, parts.next()?, Path::new(parts.next()?)))
    })
}

/// Whether all files in the record are as they were. Once they are old enough it goes on without their content.
pub fn same(record: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(record) else { return false };
    let now = SystemTime::now();
    let mut settled = String::new();
    let mut news = false;
    for line in lines(&text) {
        let Some((before, hash, path)) = line else { return false };
        let mut hash = hash;
        if !before.is_empty() {
            let (stamp, changed) = stamp(path).unwrap_or((NONE.to_string(), now));
            if stamp != before || hash != "-" && content(path).as_deref() != Some(hash) {
                return false;
            }
            if hash != "-" && changed + SETTLED < now {
                (hash, news) = ("-", true);
            }
        }
        settled.push_str(&format!("{before}\t{hash}\t{}\n", path.display()));
    }
    if news {
        // If this fails, the next one looks at the content again.
        let new = record.with_extension(format!("{}.tmp", std::process::id()));
        let _ = std::fs::write(&new, settled).and_then(|_| std::fs::rename(&new, record));
        let _ = std::fs::remove_file(&new);
    }
    true
}

/// One value for all files of a record as they are now, if it holds.
pub fn digest(record: &Path) -> Option<String> {
    let text = std::fs::read_to_string(record).ok()?;
    let mut all = crate::lock::Sha256::new();
    for line in lines(&text) {
        let (stamp, _, path) = line?;
        all.update(format!("{stamp}\t{}\n", path.display()).as_bytes());
    }
    Some(all.finish())
}

/// The files in a record that are there, and the frameworks that they are from.
pub fn named(record: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let text = std::fs::read_to_string(record).unwrap_or_default();
    let (mut files, mut frameworks) = (Vec::new(), Vec::new());
    for (stamp, _, path) in lines(&text).flatten().filter(|(stamp, ..)| *stamp != NONE) {
        if stamp.is_empty() { &mut frameworks } else { &mut files }.push(path.to_path_buf());
    }
    (files, frameworks)
}

/// What a C compiler writes with `-MD`: `x.o: x.c a\ b.h \`, in the syntax of make.
pub fn headers(rule: &str) -> Vec<PathBuf> {
    let mut all = Vec::new();
    let mut name = String::new();
    // After the target, which has neither spaces nor a colon.
    let mut rest = rule.split_once(": ").or_else(|| rule.split_once(":\\")).map_or("", |(_, files)| files).chars().peekable();
    while let Some(c) = rest.next() {
        match (c, rest.peek()) {
            ('\\', Some('\n' | '\r')) => {}
            ('\\', Some(next @ (' ' | '#' | '\\' | '\t' | ':'))) => {
                name.push(*next);
                rest.next();
            }
            ('$', Some('$')) => {
                name.push('$');
                rest.next();
            }
            (c, _) if c.is_whitespace() => all.extend(Some(std::mem::take(&mut name)).filter(|n| !n.is_empty()).map(PathBuf::from)),
            (c, _) => name.push(c),
        }
    }
    all.extend(Some(name).filter(|n| !n.is_empty()).map(PathBuf::from));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_of_make() {
        let rule = "o: \\\n  /a/x.c h\\ h.h s\\#x$$.h \\\n  b.h\n";
        assert_eq!(headers(rule), ["/a/x.c", "h h.h", "s#x$.h", "b.h"].map(PathBuf::from));
        assert_eq!(headers("o:"), Vec::<PathBuf>::new());
    }

    #[test]
    fn records_notice_changes() {
        let dir = std::env::temp_dir().join(format!("saanru-inputs-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("X.sdk/A.framework")).unwrap();
        let file = |name: &str| dir.join(name);
        for name in ["a.h", "X.sdk/SDKSettings.json", "X.sdk/A.framework/A.h"] { std::fs::write(file(name), "one").unwrap(); }
        let mut inputs = Inputs::default();
        for name in ["a.h", "missing.h", "X.sdk/A.framework/A.h"] { inputs.add(file(name)); }
        let record = file("record");
        let write = |since: SystemTime| {
            let (text, sure) = inputs.record(since);
            std::fs::write(&record, text).unwrap();
            sure
        };
        let later = || begin(&dir);
        let since = later();
        std::fs::write(file("a.h"), "one").unwrap();
        assert!(!write(since), "changed after the build began");
        assert!(write(later()) && same(&record));
        assert_eq!(named(&record), (vec![file("X.sdk/SDKSettings.json"), file("a.h")], vec![file("X.sdk/A.framework")]));
        let before = digest(&record);
        assert!(same(&record) && digest(&record) == before);
        std::fs::write(file("X.sdk/A.framework/A.h"), "two").unwrap();
        assert!(same(&record), "only the settings of an SDK count");
        for (name, text) in [("a.h", "two"), ("a.h", "long"), ("missing.h", ""), ("X.sdk/SDKSettings.json", "two")] {
            assert!(write(later()) && same(&record));
            std::fs::write(file(name), text).unwrap();
            assert!(!same(&record), "{name}");
        }
        assert!(write(later()) && digest(&record) != before);
        std::fs::remove_file(file("a.h")).unwrap();
        assert!(!same(&record), "gone");
        std::fs::write(&record, "damaged").unwrap();
        assert!(!same(&record));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
