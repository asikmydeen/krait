//! `[link]` of `saanru.toml`: what a program is linked with besides its own C. This says what may
//! stand there, what all packages of a program come to on one system, and how flags for the C
//! compiler are taken apart. `objects.rs` compiles the sources, and `cache.rs` keeps the program.

use crate::manifest::Error;
use crate::objects::Object;
use crate::toml::{Entry, Table, Value};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

/// A system with a table of its own in `[link]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum System { #[default] Linux, Mac, Ios }

impl System {
    pub const HERE: System = if cfg!(target_os = "macos") { System::Mac } else { System::Linux };

    /// That of a `--target`, or this one.
    pub fn of(target: Option<&str>) -> System {
        match target {
            None => System::HERE,
            Some(t) if t.contains("apple-ios") => System::Ios,
            Some(t) if ["apple", "macos", "darwin"].iter().any(|w| t.contains(w)) => System::Mac,
            Some(_) => System::Linux,
        }
    }

    pub fn is_apple(self) -> bool { self != System::Linux }

    fn key(self) -> &'static str { match self { System::Linux => "linux", System::Mac => "macos", System::Ios => "ios" } }
}

/// One table: `[link]`, `[link.macos]`, `[link.ios]` or `[link.linux]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub libs: Vec<String>,
    pub frameworks: Vec<String>,
    /// Files in the package, each with the line that names it.
    pub sources: Vec<(String, usize)>,
    pub flags: Vec<String>,
}

/// What `[link]` of a package says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    all: Part,
    macos: Part,
    ios: Part,
    linux: Part,
}

const SYSTEMS: [&str; 3] = ["macos", "ios", "linux"];
const KEYS: [&str; 7] = ["libs", "frameworks", "sources", "flags", "macos", "ios", "linux"];
/// Which files are compiled. The last three are C++, whose library the program then gets too.
const SOURCES: [&str; 5] = ["c", "m", "mm", "cpp", "cc"];

fn ends_in(path: &str, all: &[&str]) -> bool {
    Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| all.contains(&e))
}

impl Link {
    /// Every key counts here, also those of a system that this is not: with a wrong one a program would
    /// miss something without a word.
    pub fn read(entry: &Entry) -> Result<Link, Error> {
        let table = |e: &Entry, name: &str| match &e.value {
            Value::Table(t) => part(t, name),
            _ => Err(Error { line: e.line, msg: format!("`{name}` is a section; write `[{name}]`") }),
        };
        let mut link = Link { all: table(entry, "link")?, ..Link::default() };
        let inner = |key: &str| entry.value.table().and_then(|t| t.get(key));
        if let Some(e) = inner("macos") { link.macos = table(e, "link.macos")?; }
        if let Some(e) = inner("ios") { link.ios = table(e, "link.ios")?; }
        if let Some(e) = inner("linux") { link.linux = table(e, "link.linux")?; }
        Ok(link)
    }

    /// What counts on this system.
    pub fn on(&self, system: System) -> [&Part; 2] {
        [&self.all, match system { System::Mac => &self.macos, System::Ios => &self.ios, System::Linux => &self.linux }]
    }

    /// The sources for any system.
    pub fn sources(&self) -> impl Iterator<Item = &(String, usize)> {
        [&self.all, &self.macos, &self.ios, &self.linux].into_iter().flat_map(|p| &p.sources)
    }

    /// A line for each system about what a package brings into a program.
    pub fn told(&self) -> Vec<String> {
        [(&self.all, ""), (&self.macos, " on macOS"), (&self.ios, " on iOS"), (&self.linux, " on Linux")].into_iter().filter(|(p, _)| **p != Part::default()).map(|(p, on)| {
            let mut said = Vec::new();
            if !p.sources.is_empty() {
                let files: Vec<&str> = p.sources.iter().map(|(f, _)| f.as_str()).collect();
                said.push(format!("compiles {}", files.join(", ")));
            }
            let named: Vec<&str> = p.libs.iter().chain(&p.frameworks).map(String::as_str).collect();
            if !named.is_empty() { said.push(format!("links {}", named.join(", "))); }
            if !p.flags.is_empty() { said.push(format!("gives the C compiler {}", p.flags.join(" "))); }
            // Somebody else wrote this, and it must not move the cursor.
            let said = said.join(", ").replace(char::is_control, " ");
            format!("{said}{on}{}", if p.sources.is_empty() { "" } else { " (effect `extern`)" })
        }).collect()
    }
}

fn part(table: &Table, name: &str) -> Result<Part, Error> {
    let mut part = Part::default();
    for e in &table.entries {
        let at = |msg: String| Error { line: e.line, msg };
        // Several in one string are apart by spaces, and by commas as well. One in a list is whole.
        let words = |commas: bool| -> Option<Vec<String>> {
            Some(match &e.value {
                Value::List(all) if !commas => all.iter().map(|v| v.text().map(str::to_string)).collect::<Option<_>>()?,
                Value::List(all) => all.iter().map(Value::text).collect::<Option<Vec<_>>>()?.into_iter().flat_map(|l| split(l, true)).collect(),
                v => split(v.text()?, commas),
            })
        };
        match e.key.as_str() {
            "libs" => part.libs = words(true).ok_or_else(|| at("`libs` takes the names of libraries, as in `libs = \"sqlite3 m\"`".into()))?,
            "frameworks" if name == "link.linux" => return Err(at("frameworks are of macOS; write them under `[link.macos]`".into())),
            "frameworks" => part.frameworks = words(true).ok_or_else(|| at("`frameworks` takes the names of frameworks, as in `frameworks = [\"AVFoundation\"]`".into()))?,
            "sources" => {
                let files = match &e.value {
                    Value::Text(one) => Some(vec![one.clone()]),
                    _ => words(false),
                };
                let files = files.ok_or_else(|| at("`sources` takes an array of files in this folder, as in `sources = [\"interop/shop.c\"]`".into()))?;
                for file in files {
                    source(&file).map_err(at)?;
                    part.sources.push((file, e.line));
                }
            }
            "flags" => {
                let flags = words(false).ok_or_else(|| at("`flags` takes an array of flags for the C compiler, as in `flags = [\"-fobjc-arc\"]`".into()))?;
                allowed(&flags).map_err(at)?;
                part.flags = flags;
            }
            system if name == "link" && SYSTEMS.contains(&system) => {}
            key => {
                let known = || KEYS.into_iter().filter(|k| name == "link" || !SYSTEMS.contains(k));
                let fix = match crate::suggest::closest(key, known()).first() {
                    Some(k) => format!("did you mean `{k}`?"),
                    None => format!("there are {}", known().collect::<Vec<_>>().join(", ")),
                };
                return Err(at(format!("unknown key `{key}` in `[{name}]`; {fix}")));
            }
        }
    }
    Ok(part)
}

fn split(text: &str, commas: bool) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || commas && c == ',').filter(|w| !w.is_empty()).map(str::to_string).collect()
}

fn source(file: &str) -> Result<(), String> {
    if !crate::registry::is_inside(file) || file.starts_with('-') {
        return Err(format!("`{file}` is no file in this folder, where `sources` have to be"));
    }
    if !ends_in(file, &SOURCES) {
        return Err(format!("`{file}` is no source file; `sources` takes .c, .cpp, .cc, .m and .mm"));
    }
    Ok(())
}

/// Flags of the C compiler whose argument can be the next word.
const TAKES_ONE: [&str; 24] = [
    "-I", "-F", "-B", "-D", "-U", "-x", "-o", "-A", "-MF", "-MT", "-MQ", "-include", "-imacros", "-isystem", "-iquote", "-idirafter", "-iframework", "-isysroot", "-arch",
    "-target", "-Xclang", "-Xassembler", "-Xpreprocessor", "-mllvm",
];
/// The same for those that only the linker needs. `-sectcreate` has two more, which are words like files.
const LINKER_TAKES_ONE: [&str; 27] = [
    "-L", "-l", "-T", "-u", "-z", "-e", "-Xlinker", "-framework", "-weak_framework", "-reexport_framework", "-weak_library", "-reexport_library", "-force_load", "-rpath",
    "-install_name", "-current_version", "-compatibility_version", "-undefined", "-exported_symbols_list", "-unexported_symbols_list", "-order_file", "-bundle_loader",
    "-umbrella", "-allowable_client", "-client_name", "-init", "-sectcreate",
];
/// Those with a path, which some of them also take without a space.
const TAKES_PATH: [&str; 16] = [
    "-I", "-L", "-F", "-B", "-T", "-isystem", "-iquote", "-idirafter", "-iframework", "-isysroot", "-force_load", "-exported_symbols_list", "-unexported_symbols_list",
    "-order_file", "-weak_library", "-reexport_library",
];
const JOINS_PATH: [&str; 8] = ["-I", "-L", "-F", "-B", "-isystem", "-iquote", "-idirafter", "-iframework"];

/// A part of a command line: a flag, the argument that is a word of its own, or a file.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Word<'a> {
    Flag(&'a str),
    With(&'a str, &'a str),
    File(&'a str),
}

fn words(flags: &[String]) -> Vec<Word<'_>> {
    let mut all = Vec::new();
    let mut it = flags.iter().map(String::as_str);
    while let Some(f) = it.next() {
        all.push(if !f.starts_with('-') {
            Word::File(f)
        } else if TAKES_ONE.contains(&f) || LINKER_TAKES_ONE.contains(&f) {
            it.next().map_or(Word::Flag(f), |with| Word::With(f, with))
        } else {
            Word::Flag(f)
        });
    }
    all
}

/// Whether a flag changes what the compiler makes or where it writes, or reads more flags from a file. Then
/// nobody knows which files a program is made of.
fn is_opaque(flag: &str) -> bool {
    ["-c", "-S", "-E", "-o", "-x", "--coverage", "-ftest-coverage"].contains(&flag)
        || ["@", "-M", "-save-temps", "-fprofile", "-ftime-", "-o", "-x"].iter().any(|start| flag.starts_with(start))
}

/// Whether these flags can stand in a `saanru.toml`.
fn allowed(flags: &[String]) -> Result<(), String> {
    for word in words(flags) {
        match word {
            Word::File(f) if ends_in(f, &SOURCES) => return Err(format!("`{f}` is a source file; write it under `sources`")),
            Word::Flag(f) | Word::With(f, _) | Word::File(f) if is_opaque(f) => return Err(format!("`{f}` cannot stand in `flags`: Saanru says what is compiled, and where it goes")),
            Word::Flag(f) => {
                if let Some((first, rest)) = f.split_once(char::is_whitespace).filter(|(first, _)| TAKES_ONE.contains(first) || LINKER_TAKES_ONE.contains(first)) {
                    return Err(format!("`{f}` is one argument with a space in it; write `\"{first}\", \"{}\"`", rest.trim()));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The flags of the package in `dir`, whose paths start there, for a command that starts elsewhere.
fn at_home(dir: &Path, flags: &[String]) -> Vec<String> {
    let full = |path: &str| dir.join(path).display().to_string();
    // A word such as `gold` or `c99` is no path, also if there is a folder of that name.
    let is_there = |path: &str| path.contains(['/', '.']) && Path::new(path).is_relative() && dir.join(path).exists();
    let there = |path: &str| if is_there(path) { full(path) } else { path.to_string() };
    let mut out = Vec::new();
    for word in words(flags) {
        match word {
            Word::File(f) => out.push(there(f)),
            // The name of a header can also be one that the folders of `-I` have.
            Word::With(f @ ("-include" | "-imacros"), path) => out.extend([f.to_string(), there(path)]),
            Word::With(f, path) if TAKES_PATH.contains(&f) => out.extend([f.to_string(), full(path)]),
            Word::With(f @ ("-Xlinker" | "-Xclang"), with) => out.extend([f.to_string(), there(with)]),
            Word::With(f, with) => out.extend([f.to_string(), with.to_string()]),
            Word::Flag(f) => {
                let joined = JOINS_PATH.iter().filter_map(|p| Some((*p, f.strip_prefix(p)?)));
                // `-isystem` begins like nothing else, and `-I` like none of the others.
                out.push(match joined.max_by_key(|(p, _)| p.len()) {
                    Some((p, path)) if !path.is_empty() => format!("{p}{}", full(path.trim_start_matches('='))),
                    _ if f.starts_with("-Wl,") => f.split(',').map(there).collect::<Vec<_>>().join(","),
                    _ => match f.split_once('=') {
                        Some((name, value)) if !f.starts_with("-D") => format!("{name}={}", there(value)),
                        _ => f.to_string(),
                    },
                });
            }
        }
    }
    out
}

/// What of the flags for a whole program is for a source file that is compiled alone.
pub fn for_sources(flags: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for word in words(flags) {
        match word {
            Word::File(_) => {}
            Word::With(f, _) if LINKER_TAKES_ONE.contains(&f) => {}
            Word::Flag(f) if f.starts_with("-l") || f.starts_with("-L") || f.starts_with("-Wl,") => {}
            Word::Flag(f) => out.push(f.to_string()),
            Word::With(f, with) => out.extend([f.to_string(), with.to_string()]),
        }
    }
    out
}

/// A file that a program needs compiled.
#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    /// Those of its package.
    flags: Vec<String>,
    /// The package, the file as it is written, and where it says so.
    pub package: String,
    pub name: String,
    pub manifest: PathBuf,
    pub line: usize,
}

/// What `[link]` of all packages of a program comes to, with `--link`.
#[derive(Clone, Debug, Default)]
pub struct Linked {
    pub libs: Vec<String>,
    pub frameworks: Vec<String>,
    pub sources: Vec<Source>,
    pub flags: Vec<String>,
    /// The flags as the packages write them, for `saanru.lock`: they are the same in every folder.
    pub written: Vec<String>,
    system: System,
}

impl Linked {
    pub fn new(system: System) -> Linked {
        Linked { system, ..Linked::default() }
    }

    /// Adds what the package in `dir` says. The project itself comes `first`: what it repeats, stays.
    pub fn add(&mut self, name: &str, dir: &Path, link: &Link, first: bool) {
        let parts = link.on(self.system);
        let flags: Vec<String> = parts.iter().flat_map(|p| at_home(dir, &p.flags)).collect();
        self.written.extend(parts.iter().flat_map(|p| p.flags.clone()));
        for part in parts {
            self.libs.extend(part.libs.iter().filter(|l| first || !self.libs.contains(l)).cloned().collect::<Vec<_>>());
            for f in &part.frameworks {
                if self.system.is_apple() && !self.frameworks.contains(f) { self.frameworks.push(f.clone()); }
            }
            self.sources.extend(part.sources.iter().map(|(file, line)| Source {
                path: near(&dir.join(file)),
                flags: flags.clone(),
                package: name.to_string(),
                name: file.clone(),
                manifest: dir.join("saanru.toml"),
                line: *line,
            }));
        }
        // The version of a language is a matter of the sources.
        self.flags.extend(flags.into_iter().filter(|f| !f.starts_with("-std=")));
    }

    pub fn is_empty(&self) -> bool {
        self.libs.is_empty() && self.frameworks.is_empty() && self.sources.is_empty() && self.flags.is_empty()
    }

    /// Compiles the sources. `how` is for all that the program is made of, `cc_flags` what the user added.
    pub fn compile(&self, cc: &Path, toolchain: Option<&str>, how: &[String], cc_flags: &[String]) -> Result<Vec<Object>, String> {
        let more = for_sources(cc_flags);
        let jobs = self.sources.iter().map(|s| {
            // Nobody asked for the warnings of a library, unless its own flags do.
            let quiet = !s.flags.iter().any(|f| f.starts_with("-W") && !f.starts_with("-Wl,"));
            let flags = how.iter().cloned().chain(quiet.then(|| "-w".to_string())).chain(for_sources(&s.flags)).chain(more.clone());
            (s.path.clone(), flags.collect())
        });
        crate::objects::compile_all(cc, toolchain, jobs.collect())
    }

    /// What comes after the objects and the flags.
    pub fn libraries(&self) -> Vec<String> {
        let mut out: Vec<String> = self.libs.iter().map(|l| format!("-l{l}")).collect();
        out.extend(self.frameworks.iter().flat_map(|f| ["-framework".to_string(), f.clone()]));
        if self.sources.iter().any(|s| ends_in(&s.name, &SOURCES[2..])) {
            let theirs = self.system.is_apple() || self.flags.iter().any(|f| f == "-stdlib=libc++");
            out.push(if theirs { "-lc++" } else { "-lstdc++" }.to_string());
        }
        out
    }
}

/// A path as a message of the compiler shows it best.
fn near(path: &Path) -> PathBuf {
    let path: PathBuf = path.components().collect();
    match std::env::current_dir().ok().and_then(|dir| path.strip_prefix(dir).ok().map(Path::to_path_buf)) {
        Some(short) if !short.as_os_str().is_empty() => short,
        _ => path,
    }
}

/// The source files among `--cc-flags`, and the flags without them. `None` if these flags make more than a
/// program, or name a file that is neither source, object nor library.
pub fn take_sources(flags: &[String]) -> Option<(Vec<PathBuf>, Vec<String>)> {
    let (mut files, mut rest) = (Vec::new(), Vec::new());
    for word in words(flags) {
        match word {
            Word::Flag(f) | Word::With(f, _) | Word::File(f) if is_opaque(f) => return None,
            Word::File(f) if ends_in(f, &SOURCES) => files.push(PathBuf::from(f)),
            // A shared library can have its version at the end.
            Word::File(f) if ends_in(f, &["o", "a", "so", "dylib", "tbd"]) || f.contains(".so.") => rest.push(f.to_string()),
            Word::File(_) => return None,
            Word::Flag(f) => rest.push(f.to_string()),
            Word::With(f, with) => rest.extend([f.to_string(), with.to_string()]),
        }
    }
    Some((files, rest))
}

/// The commands that make a program of its C.
pub struct Make<'a> {
    pub cc: &'a Path,
    /// Its C, unless that is among the objects.
    pub c: Option<&'a Path>,
    pub out: &'a Path,
    /// Where its object file can be, if it needs one.
    pub object: PathBuf,
    pub how: Vec<OsString>,
    pub linked: &'a Linked,
    pub objects: &'a [Object],
    pub cc_flags: &'a [String],
    /// Files and libraries. On Linux their order counts.
    pub last: Vec<String>,
}

impl Make<'_> {
    /// Flags of a package can change what C means, as `-ffast-math` does. They are for its own sources and
    /// for the linker, so then the C of the program is compiled before, without them.
    pub fn commands(&self) -> Vec<Command> {
        let start = || {
            let mut cmd = Command::new(self.cc);
            cmd.args(&self.how);
            cmd
        };
        let mut all = Vec::new();
        let mut link = start();
        link.arg("-o").arg(self.out);
        if !self.linked.flags.is_empty() {
            link.arg("-Wno-unused-command-line-argument");
        }
        if let Some(c) = self.c {
            if self.linked.flags.is_empty() {
                link.arg(c);
            } else {
                let mut first = start();
                first.args(["-Wno-unused-command-line-argument", "-c", "-o"]).arg(&self.object).arg(c).args(for_sources(self.cc_flags));
                all.push(first);
                link.arg(&self.object);
            }
        }
        // Those in `--cc-flags` have the same headers as the sources of packages.
        if words(self.cc_flags).iter().any(|w| matches!(w, Word::File(f) if ends_in(f, &SOURCES))) {
            link.args(crate::objects::include_flags());
        }
        link.args(self.objects.iter().map(|o| &o.path)).args(self.arguments());
        all.push(link);
        all
    }

    /// Runs them, and gives what the linker said on stdout: with `trace` the files that it read.
    pub fn run(&self, trace: bool) -> Result<Vec<u8>, String> {
        let mut all = self.commands();
        if let Some(last) = all.last_mut().filter(|_| trace) {
            last.arg("-Wl,-t");
        }
        all.into_iter().try_fold(Vec::new(), |_, cmd| output(cmd)).map_err(|why| match missing_frameworks(&why, self.linked, self.objects) {
            Some(more) => format!("{why}\n{more}"),
            None => why,
        })
    }

    /// Runs them for `saanru build`, where the user sees what a compiler says as it comes.
    pub fn run_aloud(&self) -> std::io::Result<ExitStatus> {
        let mut all = self.commands();
        let last = all.pop();
        for mut cmd in all {
            let done = cmd.status()?;
            if !done.success() { return Ok(done); }
        }
        let mut last = last.expect("one of them links");
        if self.objects.is_empty() || !self.linked.system.is_apple() {
            return last.status();
        }
        let out = last.stdin(Stdio::null()).stdout(Stdio::inherit()).stderr(Stdio::piped()).spawn()?.wait_with_output()?;
        let said = String::from_utf8_lossy(&out.stderr);
        eprint!("{said}");
        if let Some(more) = missing_frameworks(&said, self.linked, self.objects) {
            eprintln!("{more}");
        }
        Ok(out.status)
    }

    /// All that the linker gets besides objects.
    pub fn arguments(&self) -> Vec<String> {
        self.linked.flags.iter().chain(self.cc_flags).chain(&self.last).cloned().collect()
    }
}

/// Runs a compiler, and gives what it said on stdout.
pub fn output(mut cmd: Command) -> Result<Vec<u8>, String> {
    let name = Path::new(cmd.get_program()).display().to_string();
    match cmd.stdin(Stdio::null()).output() {
        Ok(o) if o.status.success() => Ok(o.stdout),
        Ok(o) => Err(format!("`{name}` failed with {}\n{}", o.status, String::from_utf8_lossy(&o.stderr).trim_end())),
        Err(e) => Err(format!("cannot run `{name}`: {e}")),
    }
}

/// Whether a link failed because this linker has no `-t`, with which others name their files.
pub fn knows_no_trace(said: &str) -> bool {
    let about = |l: &str| ["option", "argument", "arg:", "flag"].iter().any(|w| l.contains(w)) && ["unknown", "unrecogni", "unsupported", "invalid"].iter().any(|w| l.contains(w));
    said.lines().any(|l| l.split(|c: char| c.is_whitespace() || "'\"`,:".contains(c)).any(|w| w == "-t") && about(l))
}

/// The files that the linker says it read, or `None` if it does not say so in a way that is known. `ours` are
/// folders with what was made for it.
pub fn traced(said: &[u8], ours: &[&Path]) -> Option<Vec<PathBuf>> {
    let mut files = Vec::new();
    // Old versions of GNU ld begin with `/usr/bin/ld: mode elf_x86_64`.
    for line in std::str::from_utf8(said).ok()?.lines().map(str::trim).filter(|l| !l.is_empty() && !l.contains("ld: mode ")) {
        // A member of an archive is `lib.a(member.o)`, or `(lib.a)member.o` in old versions of GNU ld, which also
        // write `-lm (/usr/lib/libm.so)`.
        let inner = |text: &str| Some(text.split_once('(')?.1.split_once(')')?.0.to_string());
        let file = if line.starts_with('(') || line.starts_with("-l") { inner(line)? } else { line.to_string() };
        let path = match file.rfind('(') {
            Some(at) if file.ends_with(')') && !Path::new(&file).exists() => PathBuf::from(&file[..at]),
            _ => PathBuf::from(file),
        };
        if ours.iter().any(|d| path.starts_with(d)) || files.last() == Some(&path) {
            continue;
        }
        if path.is_file() {
            files.push(path);
        } else if !path.extension().is_some_and(|e| e == "o") || ![std::env::temp_dir(), "/tmp".into(), "/var/tmp".into()].iter().any(|t| path.starts_with(t)) {
            // Only object files that the compiler made for itself are gone by now.
            return None;
        }
    }
    (!files.is_empty()).then_some(files)
}

/// Files that these arguments name, and those that the linker would take before the ones it `read` if they were
/// there: a library in a folder that it looks at earlier. Scripts of the linker are among them, which some
/// linkers read without a word.
pub fn watched(arguments: &[String], read: &[PathBuf], apple: bool) -> Vec<PathBuf> {
    let (mut names, mut dirs, mut frameworks, mut homes, mut files) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for word in words(arguments) {
        match word {
            Word::File(f) => files.push(PathBuf::from(f)),
            Word::With("-L", d) => dirs.push(PathBuf::from(d)),
            Word::With("-l", n) => names.push(n.to_string()),
            Word::With("-F" | "-iframework", d) => homes.push(PathBuf::from(d)),
            Word::With("-framework" | "-weak_framework", n) => frameworks.push(n.to_string()),
            Word::With(_, with) if Path::new(with).is_file() => files.push(PathBuf::from(with)),
            Word::With(..) => {}
            Word::Flag(f) => match (f.strip_prefix("-L"), f.strip_prefix("-l"), f.strip_prefix("-F")) {
                (Some(d), ..) => dirs.push(PathBuf::from(d)),
                (_, Some(n), _) => names.push(n.to_string()),
                (_, _, Some(d)) => homes.push(PathBuf::from(d)),
                _ if f.starts_with("-D") => {}
                _ => files.extend(f.split([',', '=']).skip(1).filter(|p| p.contains(['/', '.'])).map(PathBuf::from)),
            },
        }
    }
    dirs.extend(std::env::var_os("LIBRARY_PATH").iter().flat_map(std::env::split_paths).filter(|d| !d.as_os_str().is_empty()));
    let own = |d: &&Path| !d.ancestors().any(|a| a.extension().is_some_and(|e| e == "framework"));
    dirs.extend(read.iter().filter_map(|f| f.parent()).filter(own).map(Path::to_path_buf));
    dirs.sort();
    dirs.dedup();
    names.sort();
    names.dedup();
    let ends: &[&str] = if apple { &["tbd", "dylib", "so", "a"] } else { &["so", "a"] };
    for dir in &dirs {
        for name in &names {
            match name.strip_prefix(':') {
                Some(file) => files.push(dir.join(file)),
                None => files.extend(ends.iter().map(|e| dir.join(format!("lib{name}.{e}")))),
            }
        }
    }
    for home in &homes {
        files.extend(frameworks.iter().flat_map(|f| [home.join(format!("{f}.framework/{f}")), home.join(format!("{f}.framework/{f}.tbd"))]));
    }
    // A folder is no input: what counts in it is above.
    files.retain(|f| !f.is_dir());
    files
}

/// What a link that failed on a Mac is missing: frameworks that the sources import and nobody names. Clang links
/// some by itself, so only one that has what is undefined is meant.
pub fn missing_frameworks(said: &str, linked: &Linked, objects: &[Object]) -> Option<String> {
    if !linked.system.is_apple() { return None; }
    let symbols: Vec<&str> = said.lines().filter_map(|l| l.trim_start().strip_prefix('"')?.split_once("\", referenced from:")).map(|(s, _)| s).collect();
    if symbols.is_empty() { return None; }
    // Those that a source imports itself come before the ones that these bring along. The sources of packages are
    // the last objects.
    let others = objects.len() - linked.sources.len();
    let imported: Vec<(PathBuf, Option<&Source>)> =
        objects.iter().enumerate().flat_map(|(i, o)| o.frameworks().into_iter().map(move |f| (f, i.checked_sub(others).map(|i| &linked.sources[i])))).collect();
    let mut found: Vec<(&str, &str, Option<&Source>)> = Vec::new();
    for symbol in symbols {
        // The class `_OBJC_CLASS_$_AVAudioPlayer` is `AVAudioPlayer` in the list of a framework.
        let name = symbol.rsplit_once("$_").map_or(symbol, |(_, name)| name);
        let Some((framework, source)) = imported.iter().find(|(f, _)| exports(f, name, 0)) else { continue };
        let Some(framework) = framework.file_stem().and_then(|f| f.to_str()) else { continue };
        if !linked.frameworks.iter().any(|f| f == framework) && !found.iter().any(|(f, ..)| *f == framework) {
            found.push((framework, name.trim_start_matches('_'), *source));
        }
    }
    let manifest = found.first()?.2.map_or("saanru.toml".to_string(), |s| near(&s.manifest).display().to_string());
    let what: Vec<String> = found.iter().map(|(f, name, _)| format!("`{f}`, which has `{name}`")).collect();
    let names: Vec<String> = found.iter().map(|(f, ..)| format!("\"{f}\"")).collect();
    Some(format!("the program is not linked with {}; write {} to `frameworks` under `[link.{}]` in {manifest}", what.join(", and "), names.join(", "), linked.system.key()))
}

/// Whether a framework has the symbol, or passes on another one that has it.
fn exports(framework: &Path, name: &str, depth: usize) -> bool {
    let Some(stem) = framework.file_stem().and_then(|s| s.to_str()) else { return false };
    let Ok(text) = std::fs::read_to_string(framework.join(format!("{stem}.tbd"))) else { return false };
    let part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    let whole = |at: usize| {
        let around = [at.checked_sub(1), Some(at + name.len())];
        !around.into_iter().flatten().any(|i| text.as_bytes().get(i).is_some_and(|c| part(*c)))
    };
    if text.match_indices(name).any(|(at, _)| whole(at)) { return true; }
    let home = framework.ancestors().find(|a| a.ends_with("System/Library/Frameworks"));
    let passed = text.split("reexported-libraries:").nth(1).map_or("", |t| t.split("\n---").next().unwrap_or(t));
    depth < 2 && home.is_some_and(|home| {
        let others = passed.split('\'').filter_map(|p| p.strip_prefix("/System/Library/Frameworks/")?.split('/').next());
        others.filter(|f| framework.file_name().is_none_or(|own| own != *f)).any(|f| exports(&home.join(f), name, depth + 1))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    fn link(text: &str) -> Result<Link, String> {
        crate::manifest::parse(text, Path::new("/p/saanru.toml")).map(|m| m.link).map_err(|e| e.to_string())
    }

    #[test]
    fn link_tables() {
        let l = link("[link]\nlibs = \"sqlite3 m\"\n[link.macos]\nframeworks = [\"A\", \"B\"]\nsources = [\"interop/a b.m\"]\nflags = [\"-fobjc-arc\"]\n[link.linux]\nlibs = [\"pulse\"]\n").unwrap();
        let mut mac = Linked::new(System::Mac);
        mac.add("p", Path::new("/p"), &l, true);
        assert_eq!((mac.libs, mac.frameworks, mac.flags), (list(&["sqlite3", "m"]), list(&["A", "B"]), list(&["-fobjc-arc"])));
        assert_eq!((mac.sources[0].path.as_path(), mac.sources[0].line), (Path::new("/p/interop/a b.m"), 5));
        let mut linux = Linked::new(System::Linux);
        linux.add("p", Path::new("/p"), &l, true);
        linux.add("q", Path::new("/q"), &l, false);
        assert_eq!((linux.libs, linux.frameworks.len(), linux.sources.len()), (list(&["sqlite3", "m", "pulse"]), 0, 0));
        assert_eq!(l.told(), ["links sqlite3, m", "compiles interop/a b.m, links A, B, gives the C compiler -fobjc-arc on macOS (effect `extern`)", "links pulse on Linux"]);
        // What is for a Mac is not for a phone.
        let l = link("[link]\nlibs = \"m\"\n[link.macos]\nframeworks = \"AppKit\"\n[link.ios]\nframeworks = \"UIKit\"\n").unwrap();
        let mut phone = Linked::new(System::of(Some("aarch64-apple-ios-sim")));
        phone.add("p", Path::new("/p"), &l, true);
        assert_eq!((phone.libs, phone.frameworks), (list(&["m"]), list(&["UIKit"])));
        assert_eq!(l.told()[2], "links UIKit on iOS");
        for (text, want) in [
            ("[link]\nlib = \"m\"", "saanru.toml:2: unknown key `lib` in `[link]`; did you mean `libs`?"),
            ("[link]\nzzz = 1", "saanru.toml:2: unknown key `zzz` in `[link]`; there are libs, frameworks, sources, flags, macos, ios, linux"),
            ("[link.windows]\nlibs = \"m\"", "saanru.toml:1: unknown key `windows` in `[link]`"),
            ("[link.macos.linux]\nlibs = \"m\"", "saanru.toml:1: unknown key `linux` in `[link.macos]`"),
            ("link = \"m\"", "saanru.toml:1: `link` is a section"),
            ("[link]\nmacos = \"m\"", "saanru.toml:2: `link.macos` is a section"),
            ("[link]\nlibs = 1\nflags = { }", "saanru.toml:3: `flags` takes an array"),
            ("[link.linux]\nframeworks = \"A\"", "saanru.toml:2: frameworks are of macOS"),
            ("[link]\nsources = [\"../a.c\"]", "saanru.toml:2: `../a.c` is no file in this folder"),
            ("[link]\nsources = [\"/a.c\"]", "saanru.toml:2: `/a.c` is no file in this folder"),
            ("[link]\nsources = [\"a.swift\"]", "saanru.toml:2: `a.swift` is no source file"),
            ("[link]\nflags = [\"a.c\"]", "saanru.toml:2: `a.c` is a source file"),
            ("[link]\nflags = [\"-I x\"]", "saanru.toml:2: `-I x` is one argument with a space in it; write `\"-I\", \"x\"`"),
            ("[link]\nflags = [\"-o\", \"x\"]", "saanru.toml:2: `-o` cannot stand in `flags`"),
            ("[link]\nflags = [\"@more\"]", "saanru.toml:2: `@more` cannot stand in `flags`"),
        ] {
            let got = link(text).unwrap_err();
            assert!(got.starts_with(want), "{text}: {got}");
        }
    }

    #[test]
    fn flags_of_packages_and_commands() {
        let dir = std::env::temp_dir().join(format!("saanru-link-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        std::fs::write(dir.join("lib/x.a"), "").unwrap();
        let home = |f: &str| dir.join(f).display().to_string();
        let given = list(&["-Ilib", "-I", "other", "-DX=lib", "lib/x.a", "-Wl,-force_load,lib/x.a", "-L/usr/lib", "-framework", "lib2", "-isystem", "s", "-rpath", "@loader_path/lib", "-std=c99", "-sectcreate", "__TEXT", "__info", "lib/x.a", "-current_version", "1.0"]);
        let want = [&format!("-I{}", home("lib")), "-I", &home("other"), "-DX=lib", &home("lib/x.a"), &format!("-Wl,-force_load,{}", home("lib/x.a")),
            "-L/usr/lib", "-framework", "lib2", "-isystem", &home("s"), "-rpath", "@loader_path/lib", "-std=c99", "-sectcreate", "__TEXT", "__info", &home("lib/x.a"), "-current_version", "1.0"];
        assert_eq!(at_home(&dir, &given), want);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(for_sources(&given), list(&["-Ilib", "-I", "other", "-DX=lib", "-isystem", "s", "-std=c99"]));
        let sources = |f: &[&str]| take_sources(&list(f));
        assert_eq!(sources(&["-O0", "a.c", "-include", "b.c", "-lx", "lib.a"]), Some((vec!["a.c".into()], list(&["-O0", "-include", "b.c", "-lx", "lib.a"]))));
        for more in ["-MD", "@x", "-xc++", "a.s", "-save-temps=obj", "--coverage"] {
            assert_eq!(sources(&["-O0", more]), None, "{more}");
        }
    }

    #[test]
    fn what_linkers_say() {
        let dir = std::env::temp_dir().join(format!("saanru-trace-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("own")).unwrap();
        for f in ["a.o", "lib (1).a", "own/p.o"] { std::fs::write(dir.join(f), "").unwrap(); }
        let at = |f: &str| dir.join(f).display().to_string();
        let gone = std::env::temp_dir().join("cc-gone.o").display().to_string();
        let text = ["/usr/bin/ld: mode elf_x86_64".to_string(), at("a.o"), format!("{}(x.o)", at("lib (1).a")), at("lib (1).a"), gone, format!("-lm ({})", at("a.o")), format!("({})y.o", at("a.o")), at("own/p.o")].join("\n");
        assert_eq!(traced(text.as_bytes(), &[&dir.join("own")]), Some(vec![dir.join("a.o"), dir.join("lib (1).a"), dir.join("a.o")]));
        for unknown in ["", "ld: version 1", &at("gone.a"), "/nowhere/x.o"] {
            assert_eq!(traced(unknown.as_bytes(), &[&dir]), None, "{unknown}");
        }
        let args = list(&[&format!("-L{}", at("own")), "-lz", "-Wl,-map,out.map", "-DX=a.b", "-framework", "A", "-F", "/f"]);
        let files = watched(&args, &[dir.join("a.o"), "/s/A.framework/A.tbd".into()], true);
        for want in [dir.join("own/libz.a"), dir.join("libz.tbd"), "out.map".into(), "/f/A.framework/A".into()] {
            assert!(files.contains(&want), "{want:?} in {files:?}");
        }
        assert!(!files.iter().any(|f| f.starts_with("/s") || f.ends_with("a.b")), "{files:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
